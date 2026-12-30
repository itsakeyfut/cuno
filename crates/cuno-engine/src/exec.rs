//! Running a build graph: its steps in parallel, each after those it waits
//! for, stopping at the first failure (`docs/en/specs/commands.md`,
//! "`cuno build` / `cuno check`").

use std::io;
use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc;
use std::time::{Duration, SystemTime};

use cuno_core::Env;

use crate::deps;
use crate::graph::{Graph, Quoting, Step, StepKind};
use crate::state::{NotRecorded, Records};

/// What a step's process did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Output {
    /// Whether it exited with success.
    pub success: bool,
    /// Its standard output, as written.
    pub stdout: Vec<u8>,
    /// Its standard error, as written.
    pub stderr: Vec<u8>,
}

/// Runs a step's process. A trait so the executor can be tested without
/// compilers.
pub trait Spawner: Sync {
    /// Runs `step` with exactly `env`, in `cwd`, and waits for it.
    fn run(&self, step: &Step, env: &Env, cwd: &Path) -> io::Result<Output>;

    /// [`Spawner::run`], calling `on_line` on the calling thread with each
    /// line of standard output, its newline included, as it is written,
    /// for a step whose progress is shown while it runs. The whole output
    /// is still returned. The default calls `run`, so no line is reported
    /// until the step ends.
    fn run_streaming(
        &self,
        step: &Step,
        env: &Env,
        cwd: &Path,
        on_line: &mut dyn FnMut(&[u8]),
    ) -> io::Result<Output> {
        let _ = on_line;
        self.run(step, env, cwd)
    }
}

/// Runs steps as real processes, with no input and both outputs captured,
/// at `priority` (`docs/en/specs/build.md`, "Parallelism and priority").
pub struct SystemSpawner {
    /// The priority every step starts at.
    pub priority: cuno_core::priority::Priority,
}

/// The response file `step` passes its arguments in: beside its output
/// (`docs/en/specs/build.md`, "Response files").
pub fn response_path(step: &Step) -> PathBuf {
    let mut file = step.output.clone().into_os_string();
    file.push(".rsp");
    PathBuf::from(file)
}

/// The process `step` runs, in `cwd`: its color flags first, so a color
/// flag of the user's own, later, wins; then its arguments, or `@` and the
/// response file the step was given them in before it was spawned.
fn command(step: &Step, cwd: &Path) -> Command {
    let mut command = Command::new(&step.program);
    command.args(&step.color);
    match step.response {
        None => {
            command.args(step.run_args());
        }
        Some(_) => {
            let file = response_path(step);
            // Relative to where the step runs when it is below it, as the
            // other paths given to a GCC step are.
            let named = file.strip_prefix(cwd).unwrap_or(&file);
            let mut at = std::ffi::OsString::from("@");
            at.push(named);
            command.arg(at);
        }
    }
    command
}

/// The bytes of a response file holding `args`, quoted by the `quoting`
/// rules. The arguments are on one line, since cl and clang-cl pass to
/// `/link` only the rest of its own line. Windows' rules are written in
/// UTF-16 with a byte-order mark, which MSVC's and LLVM's tools read
/// whatever the code page; GNU's are written in UTF-8
/// (`docs/en/specs/build.md`, "Response files").
pub fn response_file<'a>(
    args: impl Iterator<Item = &'a std::ffi::OsString>,
    quoting: Quoting,
) -> Vec<u8> {
    let units = |arg: &std::ffi::OsStr| -> Vec<u16> {
        #[cfg(windows)]
        {
            use std::os::windows::ffi::OsStrExt;
            arg.encode_wide().collect()
        }
        #[cfg(not(windows))]
        {
            arg.to_string_lossy().encode_utf16().collect()
        }
    };
    let mut text: Vec<u16> = Vec::new();
    for (i, arg) in args.enumerate() {
        if i > 0 {
            text.push(u16::from(b' '));
        }
        let arg = units(arg);
        match quoting {
            Quoting::Windows => cuno_core::quoting::windows_quoted(&arg, &mut text),
            Quoting::Gnu => gnu_quoted(&arg, &mut text),
        }
    }
    text.push(u16::from(b'\n'));
    match quoting {
        Quoting::Windows => [0xFEFF_u16]
            .iter()
            .chain(&text)
            .flat_map(|unit| unit.to_le_bytes())
            .collect(),
        Quoting::Gnu => String::from_utf16_lossy(&text).into_bytes(),
    }
}

/// `arg` quoted so that GNU's rules read it back unchanged: in quotes, each
/// backslash and quote escaped with a backslash.
fn gnu_quoted(arg: &[u16], out: &mut Vec<u16>) {
    let [quote, backslash] = (*b"\"\\").map(u16::from);
    out.push(quote);
    for &c in arg {
        if c == quote || c == backslash {
            out.push(backslash);
        }
        out.push(c);
    }
    out.push(quote);
}

impl SystemSpawner {
    /// Starts `step` with exactly `env`, stdin closed and both outputs
    /// piped, tied to cuno until the returned guard is dropped
    /// (`docs/en/specs/build.md`, "Parallelism and priority"). Both ways of
    /// running a step start it here, so neither can start one untied.
    fn spawn(
        &self,
        step: &Step,
        env: &Env,
        cwd: &Path,
    ) -> io::Result<(std::process::Child, cuno_core::program::EndsWithCuno)> {
        let mut command = command(step, cwd);
        command.current_dir(cwd);
        cuno_core::program::start(&mut command, env, self.priority)
    }
}

impl Spawner for SystemSpawner {
    fn run(&self, step: &Step, env: &Env, cwd: &Path) -> io::Result<Output> {
        let (child, _tied) = self.spawn(step, env, cwd)?;
        let output = child.wait_with_output()?;
        Ok(Output {
            success: output.status.success(),
            stdout: output.stdout,
            stderr: output.stderr,
        })
    }

    // The process is started as `run` starts it; its output is read line by
    // line as it is written.
    fn run_streaming(
        &self,
        step: &Step,
        env: &Env,
        cwd: &Path,
        on_line: &mut dyn FnMut(&[u8]),
    ) -> io::Result<Output> {
        use std::io::{BufRead, Read};
        let (mut child, _tied) = self.spawn(step, env, cwd)?;
        let mut stderr = child.stderr.take().expect("piped");
        let stdout = child.stdout.take().expect("piped");
        // Standard error is read on its own thread, so a child that fills
        // it while writing standard output never waits on cuno.
        let errors = std::thread::spawn(move || {
            let mut bytes = Vec::new();
            let _ = stderr.read_to_end(&mut bytes);
            bytes
        });
        let mut out = Vec::new();
        let mut reader = io::BufReader::new(stdout);
        let mut line = Vec::new();
        loop {
            match reader.read_until(b'\n', &mut line) {
                Ok(0) => break,
                Ok(_) => {
                    on_line(&line);
                    out.append(&mut line);
                }
                // Killed and waited for, so it is not left running.
                Err(e) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(e);
                }
            }
        }
        let status = child.wait()?;
        Ok(Output {
            success: status.success(),
            stdout: out,
            stderr: errors.join().unwrap_or_default(),
        })
    }
}

/// What happens while a graph runs, in the order it happens.
#[derive(Debug)]
pub enum Event<'a> {
    /// A step is about to start, with why its record did not let it be
    /// skipped (`None` when no records are kept, or its check failed). A
    /// step that is up to date never starts.
    Started(&'a Step, Option<&'a crate::state::Stale>),
    /// A step was found up to date and does not run.
    UpToDate(&'a Step),
    /// Steps are running and none has reported for [`TICK`], so a display
    /// of time-based progress can be drawn again.
    Tick,
    /// A step finished, with what it printed.
    Finished(&'a Step, &'a Output),
    /// A step was up to date, and printed something when it last
    /// succeeded, which is to be shown again (`docs/en/specs/commands.md`,
    /// "Format"). Never preceded by `Started`.
    Replayed(&'a Step, &'a [u8]),
    /// A line a running step wrote to standard output, received while it
    /// runs, for one whose progress is shown (`docs/en/specs/dependencies.md`,
    /// "Fetching and the cache"). Its output is still in `Finished`.
    Line(&'a Step, &'a [u8]),
    /// A step that succeeded read an input dated in the future, so it was
    /// left unrecorded and runs again (`docs/en/specs/build.md`, "Deciding
    /// what changed"). Reported after the step's `Finished`.
    DatedAhead(&'a Path),
}

/// How long a wait for a running step goes before [`Event::Tick`] is sent:
/// the redraw interval of the build's progress line
/// (`docs/en/specs/commands.md`, "Format").
pub const TICK: Duration = Duration::from_millis(100);

/// The steps that failed, in the order they finished.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failed(pub Vec<FailedStep>);

/// A step that failed, and which of its commands failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FailedStep {
    /// The step's index in the graph.
    pub step: usize,
    /// The command that failed: `0` for the step's own, `n` for a rule's
    /// `n`th later command; the ones after it did not run
    /// (`docs/en/specs/build.md`, "Custom rules", "Several commands").
    pub command: usize,
}

impl FailedStep {
    /// A step whose own command failed.
    pub fn own(step: usize) -> FailedStep {
        FailedStep { step, command: 0 }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Waiting,
    Running,
    Done,
    Failed,
}

/// What a step's thread reports back.
enum Report {
    /// It is not up to date and is starting.
    Starting,
    /// It wrote a line, received while it runs.
    Line(Vec<u8>),
    /// It ran, and was left unrecorded for the files dated in the future
    /// given, if any; when it failed, the command that failed.
    Ran(Output, Vec<PathBuf>, usize),
}

/// Runs `graph` with `env` in `cwd`, at most `jobs` steps at a time, each
/// once every step it waits for has succeeded. A step with
/// [`Step::whole_machine`] runs alone, with `<option> <jobs>` after its
/// arguments. With `records`, a step is
/// skipped when it is up to date (a link's inputs are the objects, so it
/// runs when one of them changed) (`docs/en/specs/build.md`, "Deciding what changed"), and recorded when
/// it succeeds. After a failure no step starts; the steps running are
/// waited for. `on` receives every start and finish, on this thread, so a
/// step's output is shown whole when it ends.
pub fn execute(
    graph: &Graph,
    (env, rule_env): (&Env, &Env),
    cwd: &Path,
    jobs: usize,
    spawner: &dyn Spawner,
    records: Option<&Records>,
    on: &mut dyn FnMut(Event<'_>),
) -> Result<(), Failed> {
    let jobs = jobs.max(1);
    let mut state = vec![State::Waiting; graph.steps.len()];
    // Why each step that runs was not up to date, for its `Started` event.
    let mut stale: Vec<Option<crate::state::Stale>> = vec![None; graph.steps.len()];
    let mut failed = Vec::new();
    let mut running = 0;
    // Whether a step that takes every slot is running.
    let mut whole_machine = false;
    // The steps some other step waits for: only their outputs are read by
    // a later step's record, so only they are worth hashing when written.
    let mut waited_for = vec![false; graph.steps.len()];
    for &a in graph.steps.iter().flat_map(|s| &s.after) {
        waited_for[a] = true;
    }
    let (done, finished) = mpsc::channel::<(usize, Report)>();
    std::thread::scope(|scope| {
        loop {
            // Passes until one finds no step up to date: a step found up to
            // date here finishes at once, and a step waiting for it may come
            // before it in the graph, so another pass looks again. Without
            // it, that step would never start, and the build would end with
            // it unrun and report success.
            let mut checked = true;
            while failed.is_empty() && checked {
                checked = false;
                for (i, step) in graph.steps.iter().enumerate() {
                    if running >= jobs || whole_machine {
                        break;
                    }
                    let ready = state[i] == State::Waiting
                        && step.after.iter().all(|&a| state[a] == State::Done);
                    if !ready {
                        continue;
                    }
                    // Checked here rather than on a thread of its own: with
                    // each file stat'ed once per build, a check is mostly
                    // lookups, and checks on many threads contend on the file
                    // system and the records' locks (#868). A check that
                    // panics runs the step, as a check that fails would.
                    if let Some(records) = records {
                        match std::panic::catch_unwind(AssertUnwindSafe(|| records.check(step))) {
                            Ok(Ok(up_to_date)) => {
                                state[i] = State::Done;
                                on(Event::UpToDate(step));
                                if up_to_date.printed {
                                    replay(step, records.saved_output(step), on);
                                }
                                checked = true;
                                continue;
                            }
                            Ok(Err(why)) => stale[i] = Some(why),
                            Err(_) => {}
                        }
                    }
                    // A step that takes every slot waits for the others to
                    // end, and nothing after it starts in the meantime: the
                    // loop stops rather than going on to the next step,
                    // which would keep the slots busy and put this step off
                    // to the end of the build.
                    if step.whole_machine.is_some() {
                        if running > 0 {
                            break;
                        }
                        whole_machine = true;
                    }
                    state[i] = State::Running;
                    running += 1;
                    let waited: Vec<&Path> = step
                        .after
                        .iter()
                        .filter(|&&a| is_an_input(&graph.steps[a].kind))
                        .map(|&a| graph.steps[a].output.as_path())
                        .collect();
                    // What the rules it waited for wrote: finished before this
                    // step started, though each is an input only if it was read.
                    let ruled: Vec<&Path> = step
                        .after
                        .iter()
                        .filter(|&&a| !is_an_input(&graph.steps[a].kind))
                        .flat_map(|&a| {
                            let s = &graph.steps[a];
                            std::iter::once(s.output.as_path())
                                .chain(s.kind.also_required().iter().map(PathBuf::as_path))
                        })
                        .collect();
                    let waited_for = waited_for[i];
                    let done = done.clone();
                    scope.spawn(move || {
                        // A panic is a failure that still reports back, so
                        // the wait below always ends.
                        let report = std::panic::catch_unwind(AssertUnwindSafe(|| {
                            let _ = done.send((i, Report::Starting));
                            // A rule runs in its own package's root, the
                            // directory its relative paths are written from
                            // (`rules::plan`), not the project's.
                            let cwd = match &step.kind {
                                StepKind::Rule { dir, .. } => dir.as_path(),
                                _ => cwd,
                            };
                            let progress = done.clone();
                            let mut on_line = |line: &[u8]| {
                                let _ = progress.send((i, Report::Line(line.to_vec())));
                            };
                            let mut command = 0;
                            let (output, ahead) = perform(
                                step,
                                (&waited, &ruled),
                                (env, rule_env),
                                (cwd, jobs),
                                spawner,
                                records,
                                &mut on_line,
                                &mut command,
                            );
                            // Hashed here, on this step's thread, so the steps
                            // waiting for it find the stamp known rather than
                            // each reading the file again on its own (#869).
                            // An output nothing waits for is never read by a
                            // record, so it is not hashed.
                            if output.success
                                && waited_for
                                && let Some(records) = records
                            {
                                records.produced(&step.output);
                            }
                            Report::Ran(output, ahead, command)
                        }))
                        .unwrap_or_else(|_| {
                            Report::Ran(
                                Output {
                                    success: false,
                                    stdout: Vec::new(),
                                    stderr: format!(
                                        "cuno failed while running {}\n",
                                        step.program.display()
                                    )
                                    .into_bytes(),
                                },
                                Vec::new(),
                                0,
                            )
                        });
                        // The receiver outlives every sender in this scope.
                        let _ = done.send((i, report));
                    });
                }
            }
            if running == 0 {
                break;
            }
            let (i, report) = loop {
                match finished.recv_timeout(TICK) {
                    Ok(report) => break report,
                    Err(mpsc::RecvTimeoutError::Timeout) => on(Event::Tick),
                    Err(mpsc::RecvTimeoutError::Disconnected) => {
                        unreachable!("a running step always reports back")
                    }
                }
            };
            let step = &graph.steps[i];
            match report {
                Report::Starting => on(Event::Started(step, stale[i].as_ref())),
                Report::Line(line) => on(Event::Line(step, &line)),
                Report::Ran(output, ahead, command) => {
                    running -= 1;
                    if step.whole_machine.is_some() {
                        whole_machine = false;
                    }
                    on(Event::Finished(step, &output));
                    for path in &ahead {
                        on(Event::DatedAhead(path));
                    }
                    if output.success {
                        state[i] = State::Done;
                    } else {
                        state[i] = State::Failed;
                        failed.push(FailedStep { step: i, command });
                    }
                }
            }
        }
    });
    if failed.is_empty() {
        Ok(())
    } else {
        Err(Failed(failed))
    }
}

/// Shows what an up-to-date step printed when it last ran, with the color
/// requested then removed when no color is requested now
/// (`docs/en/specs/commands.md`, "Format").
fn replay(step: &Step, saved: Vec<u8>, on: &mut dyn FnMut(Event<'_>)) {
    if saved.is_empty() {
        return;
    }
    let saved = if step.color.is_empty() && step.takes_color {
        cuno_core::without_color(&saved)
    } else {
        saved
    };
    on(Event::Replayed(step, &saved));
}

/// How Ninja starts each line it prints while a recipe builds: the edges
/// done and the total, which [`ninja_stage`] reads. Set for the step
/// whatever the user's `NINJA_STATUS` is, so the count is always in the
/// form [`ninja_stage`] reads.
const NINJA_STATUS: &str = "[%f/%t] ";

/// The progress that a line of a recipe's build and install reports:
/// `build <done>/<total>` from Ninja's status, `install` once CMake
/// installs; `None` for any other line.
pub fn ninja_stage(line: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(line);
    let text = text.trim_start();
    // A file installed again unchanged is `-- Up-to-date:`, not
    // `-- Installing:`.
    if text.starts_with("-- Install") || text.starts_with("-- Up-to-date:") {
        return Some("install".to_owned());
    }
    let (count, _) = text.strip_prefix('[')?.split_once(']')?;
    let (done, total) = count.split_once('/')?;
    let number = |n: &str| n.parse::<u64>().ok();
    Some(format!("build {}/{}", number(done)?, number(total)?))
}

/// Removes an incremental link's `.ilk` when a library it reads changed
/// since its record, so the linker links in full (`docs/en/specs/build.md`,
/// "Incremental linking"). A changed object passed to the link directly
/// leaves the `.ilk`: the linker sees it.
///
/// Without a readable record the `.ilk` goes too. A link removes its
/// record before it runs, so a failed or interrupted link leaves the `.ilk`
/// of an earlier one with nothing to say which library changed since.
fn reset_incremental(
    records: &Records,
    step: &Step,
    incremental: &crate::graph::Incremental,
) -> Result<(), String> {
    let library_changed = match records.changed_inputs(step) {
        None => true,
        Some(changed) => changed.iter().any(|input| {
            (incremental.libraries.iter()).any(|library| records.same_file(input, library))
        }),
    };
    if !library_changed {
        return Ok(());
    }
    match std::fs::remove_file(&incremental.ilk) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!(
            "could not remove {}: {e}",
            incremental.ilk.display()
        )),
        _ => Ok(()),
    }
}

/// Runs `step` and, with `records`, records it when it succeeds, as
/// having read what it [`Step::reads`], the outputs of the steps it
/// `waited` for, and every header its compiler named; with the files dated
/// in the future that kept it unrecorded, which it returns. What it read of
/// `ruled`, the
/// outputs of the rules it waited for, is recorded as the waited-for
/// outputs are, with no margin: this build wrote them before the step
/// started, so a rule that just ran does not leave the step unrecorded
/// (`docs/en/specs/build.md`, "Deciding what changed"). `failed_at` is
/// set to the number of a rule's later command that failed.
// Each argument is a separate input; bundling them in a struct would only
// rename them.
#[allow(clippy::too_many_arguments)]
fn perform(
    step: &Step,
    (waited, ruled): (&[&Path], &[&Path]),
    (env, rule_env): (&Env, &Env),
    (cwd, jobs): (&Path, usize),
    spawner: &dyn Spawner,
    records: Option<&Records>,
    on_line: &mut dyn FnMut(&[u8]),
    failed_at: &mut usize,
) -> (Output, Vec<PathBuf>) {
    // Before `forget`: the check reads the record this removes.
    if let (Some(records), Some(incremental)) = (records, &step.incremental)
        && let Err(message) = reset_incremental(records, step, incremental)
    {
        let output = Output {
            success: false,
            stdout: Vec::new(),
            stderr: format!("{message}\n").into_bytes(),
        };
        return (output, Vec::new());
    }

    if let Some(records) = records {
        records.forget(step);
    }
    // cuno's clock is read before the probe is made, so neither can be
    // later than the step's real start: inputs are judged against the
    // earlier of the two (`state::changed_during`).
    let started = crate::state::Started {
        process: SystemTime::now(),
        probe: records.and_then(|_| crate::state::start_probe(&step.output)),
    };
    // A step that takes every slot runs with the job count after its
    // arguments. The record below is made from the step as planned, so the
    // count is no part of the command it is judged by, and another `-j`
    // does not run it again.
    let ran = step.as_run(jobs);
    // As it is shown, so what is kept is what was shown.
    let output = without_echo(
        step,
        run_counting(&ran, (env, rule_env), cwd, spawner, on_line, failed_at),
    );

    if !output.success {
        return (output, Vec::new());
    }
    let Some(records) = records else {
        return (output, Vec::new());
    };
    // Before the record, so a step recorded has its output kept.
    let shown: Vec<u8> = output
        .stdout
        .iter()
        .chain(&output.stderr)
        .copied()
        .collect();
    records.save_output(step, &shown);
    let headers = match &step.headers {
        Some(headers) => std::fs::read(headers.file())
            .ok()
            .and_then(|bytes| headers.parse(&bytes)),
        None => Some(Vec::new()),
    };
    // Headers that cannot be read leave the step unrecorded: it runs again
    // next time rather than being judged on part of what it read.
    if let Some(headers) = headers {
        let read = step
            .reads
            .iter()
            .cloned()
            .chain(headers.into_iter().map(|h| deps::resolve(cwd, h)));
        // By name first, so each file read is compared only with the
        // outputs of the same name, however many rules and headers there are.
        let mut by_name: std::collections::HashMap<String, Vec<&Path>> =
            std::collections::HashMap::new();
        for &path in ruled {
            if let Some(name) = path.file_name() {
                (by_name.entry(name.to_string_lossy().to_ascii_lowercase()))
                    .or_default()
                    .push(path);
            }
        }
        let (ruled_read, inputs): (Vec<PathBuf>, Vec<PathBuf>) = read.partition(|path| {
            (path.file_name())
                .and_then(|name| by_name.get(&name.to_string_lossy().to_ascii_lowercase()))
                .is_some_and(|alike| alike.iter().any(|r| records.same_file(path, r)))
        });
        let built: Vec<PathBuf> = (waited.iter().map(|p| p.to_path_buf()))
            .chain(ruled_read)
            .collect();
        if let Err(NotRecorded::DatedAhead(ahead)) = records.record(step, &inputs, &built, started)
        {
            return (output, ahead);
        }
    }
    (output, Vec::new())
}

/// [`run_counting`], for a test that does not ask which command failed.
#[cfg(test)]
fn run(
    step: &Step,
    envs: (&Env, &Env),
    cwd: &Path,
    spawner: &dyn Spawner,
    on_line: &mut dyn FnMut(&[u8]),
) -> Output {
    run_counting(step, envs, cwd, spawner, on_line, &mut 0)
}

/// Runs one step, after making the directories of what it writes. A step
/// that cannot start fails, with the reason on its standard error. When a
/// rule's later command fails, `failed_at` is set to its number (`1` for
/// the first of `then`); otherwise it is left as it is.
fn run_counting(
    step: &Step,
    (env, rule_env): (&Env, &Env),
    cwd: &Path,
    spawner: &dyn Spawner,
    on_line: &mut dyn FnMut(&[u8]),
    failed_at: &mut usize,
) -> Output {
    let failed = |message: String| Output {
        success: false,
        stdout: Vec::new(),
        stderr: format!("{message}\n").into_bytes(),
    };
    let written = std::iter::once(step.output.as_path())
        .chain(step.kind.also_required().iter().map(PathBuf::as_path));
    for dir in written.filter_map(Path::parent) {
        if let Err(e) = std::fs::create_dir_all(dir) {
            return failed(format!("could not create {}: {e}", dir.display()));
        }
    }
    // A match, so adding a kind of step requires deciding which old outputs
    // are removed before it starts (`docs/en/specs/build.md`, "Building a
    // library"). An old archive is removed, on every compiler: `ar` adds
    // to the file that is there, so a removed source's object would stay in
    // the library; lib.exe and llvm-lib rewrite it anyway. A DLL's link
    // starts with no import library: cl makes none for a DLL that exports
    // nothing, and would leave the last one there as if it were this one's.
    // A rule starts with none of its outputs, so one it did not write this
    // time is never taken for one it did (`docs/en/specs/build.md`, "Custom
    // rules").
    let stale: Vec<&Path> = match &step.kind {
        StepKind::Archive { .. } => vec![step.output.as_path()],
        StepKind::LinkShared { import, .. } => import.as_deref().into_iter().collect(),
        StepKind::Rule { also, .. } => std::iter::once(step.output.as_path())
            .chain(also.iter().map(PathBuf::as_path))
            .chain(step.headers.as_ref().map(|h| h.file()))
            .collect(),
        StepKind::Recipe { also, clean, .. } => {
            for dir in clean {
                if let Err(e) = std::fs::remove_dir_all(dir)
                    && e.kind() != std::io::ErrorKind::NotFound
                {
                    return failed(format!("could not remove {}: {e}", dir.display()));
                }
            }
            std::iter::once(step.output.as_path())
                .chain(also.iter().map(PathBuf::as_path))
                .collect()
        }
        StepKind::Check { .. } | StepKind::Compile { .. } | StepKind::Link { .. } => Vec::new(),
    };
    for stale in stale {
        if let Err(e) = std::fs::remove_file(stale)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            return failed(format!("could not remove {}: {e}", stale.display()));
        }
    }
    // Written here rather than where the step is spawned, so that a file
    // cuno cannot write is named as such, not as the program failing to run
    // (`docs/en/specs/build.md`, "Response files").
    if let Some(quoting) = step.response
        && let Err(e) = std::fs::write(response_path(step), response_file(step.run_args(), quoting))
    {
        return failed(format!(
            "could not write {}: {e}",
            response_path(step).display()
        ));
    }
    let cleaned;
    let env = match step.kind {
        StepKind::Recipe { .. } => {
            cleaned = cuno_core::child::child_env(env, cuno_core::child::Child::Cmake).env;
            &cleaned
        }
        // Every other kind is listed, so a new one has to choose here among
        // the three environments; between the toolchain's and the rules' it
        // asks `runs_in_rule_env`, as the pipeline does when it decides
        // whether to build the rules' environment.
        StepKind::Compile { .. }
        | StepKind::Check { .. }
        | StepKind::Link { .. }
        | StepKind::Archive { .. }
        | StepKind::LinkShared { .. }
        | StepKind::Rule { .. } => {
            if step.kind.runs_in_rule_env() {
                rule_env
            } else {
                env
            }
        }
    };
    let output = match &step.kind {
        // Ninja's count, in a form `ninja_stage` reads, as each line is
        // written (`docs/en/specs/dependencies.md`, "Fetching and the cache").
        StepKind::Recipe {
            progress: Some(_), ..
        } => spawner.run_streaming(
            step,
            &env.with("NINJA_STATUS", NINJA_STATUS.into()),
            cwd,
            on_line,
        ),
        _ => spawner.run(step, env, cwd),
    }
    .unwrap_or_else(|e| failed(format!("could not run {}: {e}", step.program.display())));
    // A rule's later commands run in turn, each once the one before
    // succeeded, and their output follows the first command's. The first
    // that fails fails the step
    // (`docs/en/specs/build.md`, "Custom rules", "Several commands").
    let output = match &step.kind {
        StepKind::Rule { then, .. } if output.success && !then.is_empty() => {
            let mut output = output;
            for (n, (program, args)) in then.iter().enumerate() {
                let next = Step {
                    program: program.clone(),
                    args: args.clone(),
                    color: Vec::new(),
                    dependency: Vec::new(),
                    response: None,
                    ..step.clone()
                };
                let ran = spawner.run(&next, env, cwd).unwrap_or_else(|e| {
                    failed(format!("could not run {}: {e}", program.display()))
                });
                output.stdout.extend(ran.stdout);
                output.stderr.extend(ran.stderr);
                if !ran.success {
                    output.success = false;
                    *failed_at = n + 1;
                    break;
                }
            }
            output
        }
        _ => output,
    };
    // A match rather than an `if`, so adding a kind of step requires
    // deciding whether it needs a stamp.
    match step.kind {
        // A check writes no object, only its header file; the stamp is the
        // output its record is judged by, as an object is for a compile.
        // CMake's progress is noise once it succeeded, and if kept it would
        // be shown again on every build that skips the step; its failure is
        // shown whole (`docs/en/specs/dependencies.md`, "Building").
        StepKind::Recipe {
            ref also,
            ref stand_ins,
            ..
        } if output.success => {
            // A library the install named differently, found as `ld` would find it;
            // one the install wrote under cuno's name is kept as it is.
            for (expected, others) in stand_ins {
                if !expected.is_file()
                    && let Some(found) = others.iter().find(|f| f.is_file())
                    && let Err(e) = std::fs::copy(found, expected)
                {
                    let mut output = output;
                    output.success = false;
                    output.stderr.extend(
                        format!(
                            "could not copy {} to {}: {e}\n",
                            found.display(),
                            expected.display()
                        )
                        .into_bytes(),
                    );
                    return output;
                }
            }
            // A library the recipe names that the install did not write is
            // a recipe that does not match what CMake builds.
            let missing = std::iter::once(&step.output)
                .chain(also)
                .find(|file| !file.is_file());
            if let Some(missing) = missing {
                let mut output = output;
                output.success = false;
                output.stderr.extend(
                    format!(
                        "CMake installed no {}, which the recipe's `links` names\n",
                        missing.display()
                    )
                    .into_bytes(),
                );
                return output;
            }
            return Output {
                success: true,
                stdout: Vec::new(),
                stderr: Vec::new(),
            };
        }
        StepKind::Check { .. } if output.success => {
            if let Err(e) = std::fs::write(&step.output, b"") {
                return failed(format!("could not write {}: {e}", step.output.display()));
            }
        }
        // cl's link makes no import library for a DLL that exports nothing,
        // and does not report it. The previous one was removed above, so a
        // missing import library here means this link made none (`project-layout.md`,
        // "Libraries"). What the link printed is kept. A link that failed
        // keeps its own error.
        StepKind::LinkShared {
            import: Some(ref import),
            ref api_macro,
            ..
        } if output.success && !import.is_file() => {
            let mut output = output;
            output.success = false;
            output.stderr.extend(
                format!(
                    "{} exports nothing, so no import library was made: mark what it exports with {}\n",
                    step.output.display(),
                    api_macro
                )
                .into_bytes(),
            );
            return output;
        }
        // A rule that succeeded without writing an output it declares has
        // not done what `Cuno.toml` declares (`build.md`, "Custom rules").
        StepKind::Rule {
            ref input,
            ref also,
            ..
        } if output.success => {
            let missing: Vec<&PathBuf> = std::iter::once(&step.output)
                .chain(also)
                .filter(|path| !path.is_file())
                .collect();
            if !missing.is_empty() {
                let mut output = output;
                output.success = false;
                for path in missing {
                    output.stderr.extend(
                        format!(
                            "the rule for {} did not write {}\n",
                            input.display(),
                            path.display()
                        )
                        .into_bytes(),
                    );
                }
                return output;
            }
        }
        StepKind::Check { .. }
        | StepKind::Compile { .. }
        | StepKind::Link { .. }
        | StepKind::Archive { .. }
        | StepKind::LinkShared { .. }
        | StepKind::Rule { .. }
        | StepKind::Recipe { .. } => {}
    }
    output
}

/// Whether what a step of `kind` writes is an input of the steps that wait
/// for it. A rule's output is not: a compile waits for every rule of its
/// package only so it runs after them, and a generated header it reads is
/// named among the headers it read, so editing one shader recompiles
/// nothing that does not include what it makes (`build.md`, "Custom
/// rules", "Deciding what changed").
fn is_an_input(kind: &StepKind) -> bool {
    match kind {
        StepKind::Rule { .. } => false,
        // The libraries it installs are what a link takes.
        StepKind::Recipe { .. }
        | StepKind::Compile { .. }
        | StepKind::Check { .. }
        | StepKind::Link { .. }
        | StepKind::Archive { .. }
        | StepKind::LinkShared { .. } => true,
    }
}

/// `output` without what a step prints on every run and the user has no use
/// for: cl.exe's first line, the source's file name, when it is exactly that
/// line; and link.exe's line on a DLL's import library
/// ([`without_import_notice`]).
fn without_echo(step: &Step, output: Output) -> Output {
    let mut output = without_import_notice(step, output);
    let Some(name) = &step.echo else {
        return output;
    };
    let end = output
        .stdout
        .iter()
        .position(|&b| b == b'\n')
        .map_or(output.stdout.len(), |i| i + 1);
    let first = &output.stdout[..end];
    let first = first.strip_suffix(b"\n").unwrap_or(first);
    let first = first.strip_suffix(b"\r").unwrap_or(first);
    if is_echo(first, name) {
        output.stdout.drain(..end);
    }
    output
}

/// `output` without the line link.exe prints on every DLL it links, that it
/// made the import library and its `.exp`: the build's own bookkeeping,
/// shown in the console's language. The line is recognised by the two file
/// names in it, which are ASCII as package names are, and removed only from
/// a link that succeeded.
fn without_import_notice(step: &Step, mut output: Output) -> Output {
    let StepKind::LinkShared {
        import: Some(import),
        ..
    } = &step.kind
    else {
        return output;
    };
    let (Some(lib), Some(exp)) = (
        import.file_name().map(|n| n.to_string_lossy().into_owned()),
        import
            .with_extension("exp")
            .file_name()
            .map(|n| n.to_string_lossy().into_owned()),
    ) else {
        return output;
    };
    if !output.success {
        return output;
    }
    let holds = |line: &[u8], name: &str| line.windows(name.len()).any(|w| w == name.as_bytes());
    let kept: Vec<u8> = output
        .stdout
        .split_inclusive(|&b| b == b'\n')
        .filter(|line| !(holds(line, &lib) && holds(line, &exp)))
        .flatten()
        .copied()
        .collect();
    output.stdout = kept;
    output
}

/// Whether `line` is cl's echo of the file `name`. An ASCII name is
/// compared exactly. A name with other characters reaches cl's output in
/// the console's code page (CP932 on Japanese Windows), not UTF-8, so it is
/// recognised by its ASCII start and end around non-ASCII bytes, and by
/// holding no `:`, which no Windows file name has and every cl diagnostic
/// does (`main.cpp(3): error ...`).
fn is_echo(line: &[u8], name: &str) -> bool {
    let name = name.as_bytes();
    if name.is_ascii() {
        return line == name;
    }
    let head = name.iter().take_while(|b| b.is_ascii()).count();
    let tail = name.iter().rev().take_while(|b| b.is_ascii()).count();
    line.len() > head + tail
        && line.starts_with(&name[..head])
        && line.ends_with(&name[name.len() - tail..])
        && !line[head].is_ascii()
        && !line.contains(&b':')
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A response file holds each argument as its tool reads it back, on
    /// one line: Windows' rules (a backslash literal unless a quote
    /// follows) in UTF-16 with a byte-order mark, GNU's (every backslash
    /// and quote escaped) in UTF-8 (`docs/en/specs/build.md`, "Response
    /// files").
    ///
    /// Mutations:
    /// - GNU-quote for Windows
    /// - leave a Windows backslash before a quote single
    /// - drop the byte-order mark
    /// - write one argument to a line
    ///
    /// Each makes this test fail.
    #[test]
    fn a_response_file_is_quoted_as_its_tool_reads_it() {
        let args: Vec<std::ffi::OsString> = [
            "plain",
            r"dir with space\a b.obj",
            r#"say "hi""#,
            r"trail\ ing\",
            "",
            "日本語.obj",
            "/link",
        ]
        .iter()
        .map(Into::into)
        .collect();
        let windows = response_file(args.iter(), Quoting::Windows);
        assert_eq!(&windows[..2], [0xFF, 0xFE], "the byte-order mark");
        let units: Vec<u16> = (windows[2..].chunks(2))
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
            .collect();
        assert_eq!(
            String::from_utf16(&units).unwrap(),
            "plain \"dir with space\\a b.obj\" \"say \\\"hi\\\"\" \"trail\\ ing\\\\\" \"\" 日本語.obj /link\n"
        );
        let gnu = String::from_utf8(response_file(args.iter(), Quoting::Gnu)).unwrap();
        assert_eq!(
            gnu,
            "\"plain\" \"dir with space\\\\a b.obj\" \"say \\\"hi\\\"\" \"trail\\\\ ing\\\\\" \"\" \"日本語.obj\" \"/link\"\n"
        );
    }

    /// A custom rule runs in the rule environment, whose `PATH` puts the
    /// user's first, and every other step in the toolchain's
    /// (`docs/en/specs/build.md`, "Custom rules").
    ///
    /// Mutation: run a rule in the toolchain's environment, or a compile in
    /// the rule's, or hand the executor's step either environment for both;
    /// this test fails.
    #[test]
    fn a_rule_runs_in_the_rule_environment_and_a_compile_in_the_toolchain_s() {
        struct Paths(Mutex<Vec<Option<String>>>);
        impl Spawner for Paths {
            fn run(&self, step: &Step, env: &Env, _: &Path) -> io::Result<Output> {
                let path = env.get("PATH").map(|v| v.to_string_lossy().into_owned());
                self.0.lock().unwrap().push(path);
                // As a program would, so a rule that writes nothing does
                // not fail the run before the next step.
                std::fs::write(&step.output, "")?;
                Ok(Output {
                    success: true,
                    stdout: Vec::new(),
                    stderr: Vec::new(),
                })
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let env = |path: &str| {
            Env::from_pairs(
                [("PATH".into(), path.into())],
                cuno_core::NameCase::Sensitive,
            )
        };
        let (tool, rule_env) = (env("toolchain"), env("rule"));
        let rule = Step {
            kind: StepKind::Rule {
                input: dir.path().join("in"),
                also: Vec::new(),
                then: Vec::new(),
                beside: false,
                dir: dir.path().to_owned(),
            },
            output: dir.path().join("out"),
            ..step("gen", &[])
        };
        let compile = Step {
            output: dir.path().join("o"),
            ..step("cl", &[])
        };
        let seen = Paths(Mutex::new(Vec::new()));
        let _ = super::run(&rule, (&tool, &rule_env), dir.path(), &seen, &mut |_| {});
        let _ = super::run(&compile, (&tool, &rule_env), dir.path(), &seen, &mut |_| {});
        assert_eq!(
            *seen.0.lock().unwrap(),
            [Some("rule".to_owned()), Some("toolchain".to_owned())]
        );

        // And through the executor, which hands both on to each step.
        let seen = Paths(Mutex::new(Vec::new()));
        let graph = Graph {
            steps: vec![rule, compile],
        };
        let result = execute(
            &graph,
            (&tool, &rule_env),
            dir.path(),
            1,
            &seen,
            None,
            &mut |_| {},
        );
        assert!(result.is_ok());
        assert_eq!(
            *seen.0.lock().unwrap(),
            [Some("rule".to_owned()), Some("toolchain".to_owned())]
        );
    }

    /// A recipe step shown on the progress line runs through the streaming
    /// spawner with `NINJA_STATUS` set to the form `ninja_stage` reads; one
    /// not shown runs as before (`docs/en/specs/dependencies.md`,
    /// "Fetching and the cache").
    ///
    /// Mutation: drop `NINJA_STATUS`, or stream a step not shown; this
    /// test fails.
    #[test]
    fn a_shown_recipe_step_streams_with_ninja_s_count() {
        #[derive(Default)]
        struct Seen(Mutex<Vec<(bool, Option<String>)>>);
        impl Spawner for Seen {
            fn run(&self, _: &Step, env: &Env, _: &Path) -> io::Result<Output> {
                let status = env
                    .get("NINJA_STATUS")
                    .map(|v| v.to_string_lossy().into_owned());
                self.0.lock().unwrap().push((false, status));
                Ok(Output {
                    success: true,
                    stdout: Vec::new(),
                    stderr: Vec::new(),
                })
            }
            fn run_streaming(
                &self,
                _: &Step,
                env: &Env,
                _: &Path,
                _: &mut dyn FnMut(&[u8]),
            ) -> io::Result<Output> {
                let status = env
                    .get("NINJA_STATUS")
                    .map(|v| v.to_string_lossy().into_owned());
                self.0.lock().unwrap().push((true, status));
                Ok(Output {
                    success: true,
                    stdout: Vec::new(),
                    stderr: Vec::new(),
                })
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let recipe = |progress| Step {
            kind: StepKind::Recipe {
                also: Vec::new(),
                clean: Vec::new(),
                stand_ins: Vec::new(),
                progress,
            },
            output: dir.path().join("out"),
            ..step("cmake", &[])
        };
        let shown = recipe(Some(crate::graph::RecipeProgress {
            name: "sdl3".to_owned(),
            stage: crate::graph::RecipeStage::BuildAndInstall,
        }));
        let seen = Seen::default();
        let env = Env::from_pairs(std::iter::empty(), cuno_core::NameCase::Sensitive);
        let _ = super::run(&shown, (&env, &env), dir.path(), &seen, &mut |_| {});
        let _ = super::run(&recipe(None), (&env, &env), dir.path(), &seen, &mut |_| {});
        assert_eq!(
            *seen.0.lock().unwrap(),
            [(true, Some(NINJA_STATUS.to_owned())), (false, None)]
        );
    }

    /// A line of a recipe's build is read as Ninja's count, in the form set
    /// through `NINJA_STATUS`, or as the install starting; any other line
    /// gives no stage (`docs/en/specs/dependencies.md`, "Fetching and the
    /// cache").
    ///
    /// Mutations:
    /// - misread the count
    /// - miss the install
    /// - read another line as a stage
    /// - give `NINJA_STATUS` another form
    ///
    /// Each makes this test fail.
    #[test]
    fn a_build_line_reads_as_its_stage() {
        let status = format!("{}Building C object src/a.c.obj\n", NINJA_STATUS)
            .replace("%f", "120")
            .replace("%t", "340");
        assert_eq!(
            ninja_stage(status.as_bytes()).as_deref(),
            Some("build 120/340")
        );
        assert_eq!(
            ninja_stage(b"-- Install configuration: \"RelWithDebInfo\"\n").as_deref(),
            Some("install")
        );
        assert_eq!(
            ninja_stage(b"-- Up-to-date: C:/x/include/a.h\n").as_deref(),
            Some("install")
        );
        for other in [
            &b"-- The C compiler identification is MSVC\n"[..],
            b"[x/340] y\n",
            b"warning: something\n",
        ] {
            assert_eq!(ninja_stage(other), None, "{other:?}");
        }
    }

    /// The streaming spawner receives each line of standard output as it is
    /// written, and still hands back the whole output and the exit status.
    ///
    /// Mutation: call `on_line` with nothing, or keep only the last line;
    /// this test fails.
    #[test]
    fn a_streamed_step_is_heard_line_by_line() {
        let dir = tempfile::tempdir().unwrap();
        let (program, args): (&str, Vec<std::ffi::OsString>) = if cfg!(windows) {
            ("cmd", vec!["/C".into(), "echo one&& echo two".into()])
        } else {
            ("sh", vec!["-c".into(), "echo one; echo two".into()])
        };
        let step = Step {
            program: program.into(),
            args,
            ..step("x", &[])
        };
        let mut heard = Vec::new();
        let output = SystemSpawner {
            priority: cuno_core::priority::Priority::Normal,
        }
        .run_streaming(&step, &Env::from_process(), dir.path(), &mut |line| {
            heard.push(String::from_utf8_lossy(line).trim_end().to_owned());
        })
        .unwrap();
        assert!(output.success);
        assert_eq!(heard, ["one", "two"]);
        assert_eq!(
            String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n"),
            "one\ntwo\n"
        );
    }

    /// A recipe step whose install named the import library differently
    /// leaves the expected one as a copy of the first stand-in the install
    /// wrote, in the order given (`ld`'s); with none written it fails,
    /// naming the library (`docs/en/specs/dependencies.md`, "Building").
    ///
    /// Mutation: skip the copy, copy a later stand-in first, or let the
    /// step pass with neither; this test fails.
    #[test]
    fn a_recipe_s_import_library_is_taken_as_ld_finds_it() {
        struct Installs(Vec<(PathBuf, &'static str)>);
        impl Spawner for Installs {
            fn run(&self, _: &Step, _: &Env, _: &Path) -> io::Result<Output> {
                for (file, text) in &self.0 {
                    std::fs::write(file, text)?;
                }
                Ok(Output {
                    success: true,
                    stdout: Vec::new(),
                    stderr: Vec::new(),
                })
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let lib = dir.path().join("install/lib");
        std::fs::create_dir_all(&lib).unwrap();
        let expected = lib.join("libg.dll.a");
        let step = Step {
            package: "app".to_owned(),
            kind: StepKind::Recipe {
                also: Vec::new(),
                clean: Vec::new(),
                stand_ins: vec![(
                    expected.clone(),
                    vec![lib.join("g.dll.a"), lib.join("libg.a")],
                )],
                progress: None,
            },
            program: PathBuf::from("cmake"),
            args: Vec::new(),
            output: expected.clone(),
            after: Vec::new(),
            echo: None,
            headers: None,
            reads: Vec::new(),
            searched: Vec::new(),
            looked_for: Vec::new(),
            color: Vec::new(),
            takes_color: false,
            dependency: Vec::new(),
            response: None,
            whole_machine: None,
            incremental: None,
        };
        let env = Env::default();
        // Both stand-ins: the first in the order is taken.
        let both = Installs(vec![
            (lib.join("libg.a"), "second"),
            (lib.join("g.dll.a"), "first"),
        ]);
        assert!(super::run(&step, (&env, &env), dir.path(), &both, &mut |_| {}).success);
        assert_eq!(std::fs::read_to_string(&expected).unwrap(), "first");
        // Only the later one.
        std::fs::remove_file(lib.join("g.dll.a")).unwrap();
        let later = Installs(vec![(lib.join("libg.a"), "second")]);
        assert!(super::run(&step, (&env, &env), dir.path(), &later, &mut |_| {}).success);
        assert_eq!(std::fs::read_to_string(&expected).unwrap(), "second");
        // Neither.
        std::fs::remove_file(lib.join("libg.a")).unwrap();
        let none = super::run(
            &step,
            (&env, &env),
            dir.path(),
            &Installs(Vec::new()),
            &mut |_| {},
        );
        assert!(!none.success);
        assert!(
            String::from_utf8_lossy(&none.stderr).contains("which the recipe's `links` names"),
            "{}",
            String::from_utf8_lossy(&none.stderr)
        );
    }

    /// An import library the install wrote under cuno's name is kept as it
    /// is, though a stand-in sits beside it; and each library of the step
    /// gets its own stand-in.
    ///
    /// Mutation: copy a stand-in whatever is there, or take only the first
    /// library's; this test fails.
    #[test]
    fn an_installed_import_library_is_kept_and_each_gets_its_stand_in() {
        struct Installs(Vec<(PathBuf, &'static str)>);
        impl Spawner for Installs {
            fn run(&self, _: &Step, _: &Env, _: &Path) -> io::Result<Output> {
                for (file, text) in &self.0 {
                    std::fs::write(file, text)?;
                }
                Ok(Output {
                    success: true,
                    stdout: Vec::new(),
                    stderr: Vec::new(),
                })
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let lib = dir.path().join("install/lib");
        std::fs::create_dir_all(&lib).unwrap();
        let (g, h) = (lib.join("libg.dll.a"), lib.join("libh.dll.a"));
        let step = Step {
            package: "app".to_owned(),
            kind: StepKind::Recipe {
                also: vec![h.clone()],
                clean: Vec::new(),
                stand_ins: vec![
                    (g.clone(), vec![lib.join("libg.a")]),
                    (h.clone(), vec![lib.join("libh.a")]),
                ],
                progress: None,
            },
            program: PathBuf::from("cmake"),
            args: Vec::new(),
            output: g.clone(),
            after: Vec::new(),
            echo: None,
            headers: None,
            reads: Vec::new(),
            searched: Vec::new(),
            looked_for: Vec::new(),
            color: Vec::new(),
            takes_color: false,
            dependency: Vec::new(),
            response: None,
            whole_machine: None,
            incremental: None,
        };
        let env = Env::default();
        let installs = Installs(vec![
            (g.clone(), "g's own"),
            (lib.join("libg.a"), "g's stand-in"),
            (lib.join("libh.a"), "h's stand-in"),
        ]);
        assert!(super::run(&step, (&env, &env), dir.path(), &installs, &mut |_| {}).success);
        assert_eq!(std::fs::read_to_string(&g).unwrap(), "g's own");
        assert_eq!(std::fs::read_to_string(&h).unwrap(), "h's stand-in");
    }

    /// link.exe's line on the import library and `.exp` of a DLL it linked
    /// is not shown (it is recognised by both file names, whatever the
    /// language). Other lines are shown, including one that names only one
    /// of the files, and nothing is hidden from a link that failed or from
    /// another kind of step.
    ///
    /// Mutations:
    /// - hide nothing
    /// - hide every line
    /// - hide a line naming either file
    /// - hide it from a failed link
    ///
    /// Each makes this test fail.
    #[test]
    fn the_import_library_notice_is_not_shown() {
        let step = |kind| Step {
            package: "app".to_owned(),
            kind,
            program: PathBuf::from("cl"),
            args: Vec::new(),
            output: PathBuf::from("t/app.dll"),
            after: Vec::new(),
            echo: None,
            headers: None,
            reads: Vec::new(),
            searched: Vec::new(),
            looked_for: Vec::new(),
            color: Vec::new(),
            takes_color: false,
            dependency: Vec::new(),
            response: None,
            whole_machine: None,
            incremental: None,
        };
        let shared = step(StepKind::LinkShared {
            lib: "app".into(),
            import: Some(PathBuf::from("t/lib/app.lib")),
            api_macro: "APP_API".into(),
        });
        let printed = "   Creating library t\\lib\\app.lib and object t\\lib\\app.exp\r\nLINK : warning LNK4000: kept\r\nwarning: app.lib alone is kept\r\n";
        let output = |success| Output {
            success,
            stdout: printed.as_bytes().to_vec(),
            stderr: Vec::new(),
        };
        assert_eq!(
            without_echo(&shared, output(true)).stdout,
            b"LINK : warning LNK4000: kept\r\nwarning: app.lib alone is kept\r\n"
        );
        assert_eq!(
            without_echo(&shared, output(false)).stdout,
            printed.as_bytes()
        );
        let link = step(StepKind::Link { bin: "app".into() });
        assert_eq!(without_echo(&link, output(true)).stdout, printed.as_bytes());
    }

    use crate::deps::Headers;
    use crate::graph::StepKind;
    use std::ffi::OsStr;
    use std::path::PathBuf;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn step(name: &str, after: &[usize]) -> Step {
        Step {
            package: "app".to_owned(),
            kind: StepKind::Compile {
                source: PathBuf::from(name),
            },
            program: PathBuf::from(name),
            args: Vec::new(),
            output: PathBuf::new(),
            after: after.to_vec(),
            echo: None,
            headers: None,
            reads: Vec::new(),
            searched: Vec::new(),
            looked_for: Vec::new(),
            color: Vec::new(),
            takes_color: false,
            dependency: Vec::new(),
            response: None,
            whole_machine: None,
            incremental: None,
        }
    }

    /// A spawner whose steps take `ms` milliseconds each, fail when their
    /// program's name starts with `bad`, print their name, and record how many
    /// ran at once and in what order they started.
    #[derive(Default)]
    struct Fake {
        ms: u64,
        now: AtomicUsize,
        most: AtomicUsize,
        started: Mutex<Vec<String>>,
        /// The steps running now, by name.
        running: Mutex<Vec<String>>,
        /// Each step's start, in the order they started.
        seen: Mutex<Vec<Start>>,
    }

    /// A step's name, the others running when it started, and the
    /// arguments it ran with.
    type Start = (String, Vec<String>, Vec<std::ffi::OsString>);

    impl Spawner for Fake {
        fn run(&self, step: &Step, _env: &Env, _cwd: &Path) -> io::Result<Output> {
            let name = step.program.display().to_string();
            self.started.lock().unwrap().push(name.clone());
            let now = self.now.fetch_add(1, Ordering::SeqCst) + 1;
            self.most.fetch_max(now, Ordering::SeqCst);
            let args = step.run_args().cloned().collect();
            {
                let mut running = self.running.lock().unwrap();
                self.seen
                    .lock()
                    .unwrap()
                    .push((name.clone(), running.clone(), args));
                running.push(name.clone());
            }
            let ms = if name.starts_with("fast") { 1 } else { self.ms };
            std::thread::sleep(Duration::from_millis(ms));
            self.running.lock().unwrap().retain(|n| *n != name);
            self.now.fetch_sub(1, Ordering::SeqCst);
            Ok(Output {
                success: !name.contains("bad"),
                stdout: format!("{name}\n").into_bytes(),
                stderr: Vec::new(),
            })
        }
    }

    fn run(graph: &Graph, jobs: usize, fake: &Fake) -> (Result<(), Failed>, Vec<String>) {
        let mut seen = Vec::new();
        let result = execute(
            graph,
            (&Env::default(), &Env::default()),
            Path::new("."),
            jobs,
            fake,
            None,
            &mut |event| match event {
                Event::Started(s, _) => seen.push(format!("start {}", s.program.display())),
                Event::Finished(s, out) => seen.push(format!(
                    "end {} {}",
                    s.program.display(),
                    String::from_utf8_lossy(&out.stdout).trim_end()
                )),
                Event::DatedAhead(path) => seen.push(format!("ahead {}", path.display())),
                Event::Replayed(s, _) => seen.push(format!("replayed {}", s.program.display())),
                Event::UpToDate(s) => seen.push(format!("up to date {}", s.program.display())),
                // How often a wait ticks depends on timing, not on the graph.
                Event::Tick => {}
                Event::Line(s, line) => seen.push(format!(
                    "line {} {}",
                    s.program.display(),
                    String::from_utf8_lossy(line).trim_end()
                )),
            },
        );
        (result, seen)
    }

    /// At most `jobs` steps run at once, and as many as that when they can.
    ///
    /// Mutation: ignore `jobs`, or run one step at a time; this test fails.
    #[test]
    fn jobs_caps_the_steps_running_at_once() {
        let graph = Graph {
            steps: (0..6).map(|i| step(&format!("s{i}"), &[])).collect(),
        };
        let fake = Fake {
            ms: 40,
            ..Fake::default()
        };
        let (result, _) = run(&graph, 2, &fake);
        assert_eq!(result, Ok(()));
        assert_eq!(fake.most.load(Ordering::SeqCst), 2);
    }

    /// A step that takes every slot runs alone, with `<option> <jobs>`
    /// after its arguments; nothing starts beside it, and it waits for the
    /// steps running before it (`docs/en/specs/build.md`, "Parallelism and
    /// priority").
    ///
    /// It is the second to start: the steps after it in the list wait for
    /// it rather than taking the slots it waits for, which would put it
    /// off to the end of the build.
    ///
    /// Mutations:
    /// - start it beside other steps
    /// - start one other step, or any, beside it
    /// - let the steps after it start while it waits (`continue` for
    ///   `break`)
    /// - never give its slots back
    /// - leave the option or the count out
    ///
    /// Each makes this test fail.
    #[test]
    fn a_whole_machine_step_runs_alone_and_is_told_the_jobs() {
        let whole = Step {
            whole_machine: Some("--parallel".into()),
            incremental: None,
            ..step("whole", &[])
        };
        let graph = Graph {
            steps: vec![step("s0", &[]), whole, step("s2", &[]), step("s3", &[])],
        };
        let fake = Fake {
            ms: 40,
            ..Fake::default()
        };
        let (result, _) = run(&graph, 3, &fake);
        assert_eq!(result, Ok(()));
        let seen = fake.seen.lock().unwrap().clone();
        let order: Vec<&str> = seen.iter().map(|(n, ..)| n.as_str()).collect();
        assert_eq!(order[..2], ["s0", "whole"], "{seen:?}");
        let mut rest = order[2..].to_vec();
        rest.sort_unstable();
        assert_eq!(rest, ["s2", "s3"], "{seen:?}");
        for (name, others, args) in &seen {
            if name == "whole" {
                assert_eq!(others, &[] as &[String], "it started beside another");
                assert_eq!(args, &["--parallel", "3"].map(std::ffi::OsString::from));
            } else {
                assert!(
                    !others.iter().any(|o| o == "whole"),
                    "{name} started beside it"
                );
                assert_eq!(args, &[] as &[std::ffi::OsString], "{name}");
            }
        }
    }

    /// A step starts only after every step it waits for has finished.
    ///
    /// Mutation: start a step before those it waits for finish; this test
    /// fails.
    #[test]
    fn a_step_waits_for_those_it_comes_after() {
        let graph = Graph {
            steps: vec![step("a", &[]), step("b", &[]), step("link", &[0, 1])],
        };
        let fake = Fake {
            ms: 20,
            ..Fake::default()
        };
        let (result, seen) = run(&graph, 4, &fake);
        assert_eq!(result, Ok(()));
        let link = seen.iter().position(|e| e == "start link").unwrap();
        for done in ["end a a", "end b b"] {
            assert!(
                seen.iter().position(|e| e == done).unwrap() < link,
                "{seen:?}"
            );
        }
    }

    /// After a failure nothing new starts, the steps already running are
    /// waited for and reported, and the failure is returned.
    ///
    /// Mutation: keep starting steps after a failure, stop listening to the
    /// running ones, or report success; this test fails.
    #[test]
    fn a_failure_stops_new_steps_and_waits_for_the_running() {
        let graph = Graph {
            steps: vec![
                step("fast-bad", &[]),
                step("slow", &[]),
                step("later", &[]),
                step("link", &[0, 1, 2]),
            ],
        };
        let fake = Fake {
            ms: 60,
            ..Fake::default()
        };
        let (result, seen) = run(&graph, 2, &fake);
        assert_eq!(result, Err(Failed(vec![FailedStep::own(0)])));
        // The two start on their own threads, in either order.
        let mut started = fake.started.lock().unwrap().clone();
        started.sort();
        assert_eq!(started, ["fast-bad", "slow"], "{seen:?}");
        assert!(seen.contains(&"end slow slow".to_owned()), "{seen:?}");
    }

    /// cl.exe's first line is dropped only when it is exactly the source's
    /// file name; a line that merely contains it, and a step with no echo,
    /// keep everything.
    ///
    /// Mutation: drop the line on a partial match, drop more than the line,
    /// or drop it for a step with no echo; this test fails.
    #[test]
    fn only_an_exact_echo_line_is_dropped() {
        let echo = |name: Option<&str>| Step {
            echo: name.map(str::to_owned),
            ..step("cl", &[])
        };
        let out = |text: &str| Output {
            success: true,
            stdout: text.as_bytes().to_vec(),
            stderr: Vec::new(),
        };
        let stdout = |s: Option<&str>, text: &str| without_echo(&echo(s), out(text)).stdout;
        assert_eq!(
            stdout(Some("main.cpp"), "main.cpp\r\nwarning\r\n"),
            b"warning\r\n"
        );
        assert_eq!(stdout(Some("main.cpp"), "main.cpp"), b"");
        assert_eq!(
            stdout(Some("main.cpp"), "main.cpp(3): error C2065\r\n"),
            b"main.cpp(3): error C2065\r\n"
        );
        assert_eq!(stdout(None, "main.cpp\r\n"), b"main.cpp\r\n");
    }

    /// A step that cannot start fails with the reason, rather than stopping the run.
    ///
    /// Mutation: report it as success, or lose the reason; this test fails.
    #[test]
    fn a_step_that_cannot_start_fails_with_why() {
        struct Missing;
        impl Spawner for Missing {
            fn run(&self, _s: &Step, _e: &Env, _c: &Path) -> io::Result<Output> {
                Err(io::Error::new(io::ErrorKind::NotFound, "program not found"))
            }
        }
        let mut stderr = String::new();
        let result = execute(
            &Graph {
                steps: vec![step("cl", &[])],
            },
            (&Env::default(), &Env::default()),
            Path::new("."),
            1,
            &Missing,
            None,
            &mut |event| {
                if let Event::Finished(_, out) = event {
                    stderr = String::from_utf8_lossy(&out.stderr).into_owned();
                }
            },
        );
        assert_eq!(result, Err(Failed(vec![FailedStep::own(0)])));
        assert_eq!(stderr, "could not run cl: program not found\n");
    }

    /// A response file cuno cannot write fails the step naming the file,
    /// and the program is not run (`docs/en/specs/build.md`, "Response
    /// files").
    ///
    /// Mutation: write the file where the step is spawned, so its failure
    /// reads as the program's; this test fails.
    #[test]
    fn a_response_file_that_cannot_be_written_is_named() {
        struct Spawned;
        impl Spawner for Spawned {
            fn run(&self, _s: &Step, _e: &Env, _c: &Path) -> io::Result<Output> {
                panic!("the program was run");
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("app.exe");
        // A directory where the file would go.
        std::fs::create_dir(dir.path().join("app.exe.rsp")).unwrap();
        let mut link = step("link", &[]);
        link.kind = StepKind::Link { bin: "app".into() };
        link.output = output;
        link.response = Some(Quoting::Windows);
        let mut stderr = String::new();
        let result = execute(
            &Graph { steps: vec![link] },
            (&Env::default(), &Env::default()),
            dir.path(),
            1,
            &Spawned,
            None,
            &mut |event| {
                if let Event::Finished(_, out) = event {
                    stderr = String::from_utf8_lossy(&out.stderr).into_owned();
                }
            },
        );
        assert_eq!(result, Err(Failed(vec![FailedStep::own(0)])));
        let file = dir.path().join("app.exe.rsp");
        assert!(
            stderr.starts_with(&format!("could not write {}: ", file.display())),
            "{stderr}"
        );
    }

    /// A step whose run panics fails and reports back, so the run ends rather
    /// than waiting for it for ever.
    ///
    /// Mutation: let a panicking step report nothing; this test fails (by
    /// timing out instead of hanging the suite).
    #[test]
    fn a_panicking_step_fails_rather_than_hangs() {
        struct Panics;
        impl Spawner for Panics {
            fn run(&self, _s: &Step, _e: &Env, _c: &Path) -> io::Result<Output> {
                panic!("a bug in the spawner");
            }
        }
        let (done, finished) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let graph = Graph {
                steps: vec![step("cl", &[])],
            };
            let result = execute(
                &graph,
                (&Env::default(), &Env::default()),
                Path::new("."),
                1,
                &Panics,
                None,
                &mut |_| {},
            );
            let _ = done.send(result);
        });
        let result = finished
            .recv_timeout(Duration::from_secs(10))
            .expect("execute returned");
        assert_eq!(result, Err(Failed(vec![FailedStep::own(0)])));
    }

    /// An output directory that cannot be made is named as the failure, not
    /// the program.
    ///
    /// Mutation: report it as the program failing to run; this test fails.
    #[test]
    fn an_output_directory_that_cannot_be_made_is_named() {
        let root = tempfile::tempdir().unwrap();
        let blocker = root.path().join("target");
        std::fs::write(&blocker, "a file").unwrap();
        let step = Step {
            output: blocker.join("debug").join("a.obj"),
            ..step("cl", &[])
        };
        let mut stderr = String::new();
        let fake = Fake::default();
        let result = execute(
            &Graph { steps: vec![step] },
            (&Env::default(), &Env::default()),
            root.path(),
            1,
            &fake,
            None,
            &mut |event| {
                if let Event::Finished(_, out) = event {
                    stderr = String::from_utf8_lossy(&out.stderr).into_owned();
                }
            },
        );
        assert_eq!(result, Err(Failed(vec![FailedStep::own(0)])));
        assert!(
            stderr.starts_with(&format!(
                "could not create {}: ",
                blocker.join("debug").display()
            )),
            "{stderr}"
        );
        assert!(fake.started.lock().unwrap().is_empty());
    }

    /// cl prints a non-ASCII file name in the console's code page: `日本.cpp`
    /// arrives as CP932 bytes and is still the echo, while a diagnostic that
    /// starts with it is not.
    ///
    /// Mutation: compare the line as UTF-8 text; this test fails.
    #[test]
    fn a_non_ascii_echo_in_the_console_code_page_is_dropped() {
        let step = Step {
            echo: Some("日本.cpp".to_owned()),
            ..step("cl", &[])
        };
        let cp932_name = [0x93, 0xfa, 0x96, 0x7b, b'.', b'c', b'p', b'p'];
        let out = |line: &[u8]| Output {
            success: true,
            stdout: [line, b"\r\nnext\r\n"].concat(),
            stderr: Vec::new(),
        };
        assert_eq!(without_echo(&step, out(&cp932_name)).stdout, b"next\r\n");
        let diagnostic = [&cp932_name[..], b"(3): error C2065"].concat();
        assert_eq!(
            without_echo(&step, out(&diagnostic)).stdout,
            out(&diagnostic).stdout
        );
    }

    /// A compiler stand-in that writes its output and a dependency file naming
    /// `header`, fails while `fail` is set, and runs `during` while it
    /// "compiles".
    struct Compiles {
        header: PathBuf,
        fail: std::sync::atomic::AtomicBool,
        runs: AtomicUsize,
        during: Box<dyn Fn() + Sync>,
    }

    impl Spawner for Compiles {
        fn run(&self, step: &Step, _env: &Env, _cwd: &Path) -> io::Result<Output> {
            self.runs.fetch_add(1, Ordering::SeqCst);
            (self.during)();
            std::fs::write(&step.output, "obj")?;
            if let Some(headers) = &step.headers {
                // Named relative to the working directory, as a compiler names
                // a header found through a relative `-I`.
                let name = self.header.file_name().unwrap().to_string_lossy();
                std::fs::write(
                    headers.file(),
                    format!("out: {}\n", name.replace(' ', "\\ ")),
                )?;
            }
            Ok(Output {
                success: !self.fail.load(Ordering::SeqCst),
                stdout: Vec::new(),
                stderr: Vec::new(),
            })
        }
    }

    /// One compile of `a.cpp`, reading `a.h`, in a temporary directory.
    fn compile_case(during: Box<dyn Fn() + Sync>) -> (tempfile::TempDir, Graph, Compiles) {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("a.cpp");
        let header = root.path().join("a h.h");
        std::fs::write(&source, "int a;").unwrap();
        std::fs::write(&header, "#define A").unwrap();
        // An hour back, as a project's files are when a build starts: one
        // written just now is within the margin and leaves the step unrecorded
        // (`docs/en/specs/build.md`, "Deciding what changed").
        for file in [&source, &header] {
            std::fs::File::options()
                .write(true)
                .open(file)
                .unwrap()
                .set_modified(std::time::SystemTime::now() - Duration::from_secs(3600))
                .unwrap();
        }
        let output = root.path().join("obj").join("a.obj");
        let step = Step {
            output: output.clone(),
            headers: Some(Headers::DepFile(output.with_extension("d"))),
            reads: vec![source],
            searched: Vec::new(),
            looked_for: Vec::new(),
            color: Vec::new(),
            takes_color: false,
            dependency: Vec::new(),
            response: None,
            ..step("clang", &[])
        };
        let spawner = Compiles {
            header,
            fail: Default::default(),
            runs: AtomicUsize::new(0),
            during,
        };
        (root, Graph { steps: vec![step] }, spawner)
    }

    /// A link that waits for a compile, both recorded: a second build runs
    /// neither, and a step listed before the up-to-date step it waits for
    /// still runs once that step is found up to date.
    ///
    /// Mutations:
    /// - never find a step with dependencies up to date
    /// - check steps in one pass only
    ///
    /// Each makes this test fail.
    #[test]
    fn a_chain_of_up_to_date_steps_runs_nothing_and_a_late_waiter_still_runs() {
        let (dir, graph, spawner) = compile_case(Box::new(|| {}));
        let root = dir.path();
        let compile = graph.steps[0].clone();
        let link = |after: usize, name: &str| Step {
            kind: StepKind::Link { bin: name.into() },
            output: root.join(format!("{name}.exe")),
            headers: None,
            reads: Vec::new(),
            after: vec![after],
            ..compile.clone()
        };
        let chain = Graph {
            steps: vec![compile.clone(), link(0, "app")],
        };
        build(root, &chain, &spawner).unwrap();
        assert_eq!(spawner.runs.load(Ordering::SeqCst), 2);
        build(root, &chain, &spawner).unwrap();
        assert_eq!(spawner.runs.load(Ordering::SeqCst), 2, "nothing reran");
        // A step listed first that waits for the compile, which is up to date.
        let late = Graph {
            steps: vec![link(1, "late"), compile],
        };
        build(root, &late, &spawner).unwrap();
        assert_eq!(spawner.runs.load(Ordering::SeqCst), 3, "the late step ran");
        assert!(root.join("late.exe").is_file());
    }

    /// A step found up to date is reported as such, once, and is not
    /// started; a step that runs is not reported up to date. A progress
    /// count of finished steps relies on it (`docs/en/specs/commands.md`,
    /// "Format").
    ///
    /// Mutations: do not send `UpToDate`; send it for a step that runs too;
    /// each makes this test fail.
    #[test]
    fn a_step_found_up_to_date_is_reported_and_not_started() {
        let (dir, graph, spawner) = compile_case(Box::new(|| {}));
        let root = dir.path();
        let compile = graph.steps[0].clone();
        let link = Step {
            kind: StepKind::Link { bin: "app".into() },
            output: root.join("app.exe"),
            headers: None,
            reads: Vec::new(),
            after: vec![0],
            ..compile.clone()
        };
        let chain = Graph {
            steps: vec![compile, link],
        };
        let events = |chain: &Graph| {
            let records = Records::new([OsStr::new("v1")], &[], cuno_core::NameCase::Insensitive);
            let mut seen = Vec::new();
            execute(
                chain,
                (&Env::default(), &Env::default()),
                root,
                1,
                &spawner,
                Some(&records),
                &mut |event| match event {
                    Event::Started(s, _) => seen.push(format!("start {}", s.output.display())),
                    Event::UpToDate(s) => seen.push(format!("up to date {}", s.output.display())),
                    _ => {}
                },
            )
            .unwrap();
            seen
        };
        let [object, exe] =
            [&chain.steps[0].output, &chain.steps[1].output].map(|p| p.display().to_string());
        assert_eq!(
            events(&chain),
            [format!("start {object}"), format!("start {exe}")]
        );
        assert_eq!(
            events(&chain),
            [format!("up to date {object}"), format!("up to date {exe}")]
        );
    }

    /// Before an incremental link runs, its `.ilk` is kept when only an
    /// object it reads changed, and removed when a library changed (with
    /// the same size), when there is no record, or when the record cannot
    /// be read; a `.ilk` that cannot be removed fails the step before it
    /// starts (`docs/en/specs/build.md`, "Incremental linking").
    ///
    /// Mutations run, each making this test fail:
    /// - never remove it, or always remove it, or remove it on any change
    /// - forget the record before the check
    /// - keep it without a record, or with an unreadable one
    /// - ignore a failed removal
    #[test]
    fn an_incremental_link_starts_without_its_ilk_only_when_a_library_changed() {
        struct Sees(PathBuf, Mutex<Vec<bool>>);
        impl Spawner for Sees {
            fn run(&self, _: &Step, _: &Env, _: &Path) -> io::Result<Output> {
                self.1.lock().unwrap().push(self.0.is_file());
                Ok(Output {
                    success: true,
                    stdout: Vec::new(),
                    stderr: Vec::new(),
                })
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let (object, library, exe) = (root.join("a.obj"), root.join("l.lib"), root.join("app.exe"));
        let ilk = root.join("app.ilk");
        let link = Step {
            kind: StepKind::Link { bin: "app".into() },
            output: exe.clone(),
            incremental: Some(crate::graph::Incremental {
                ilk: ilk.clone(),
                libraries: vec![library.clone()],
            }),
            ..step("link", &[])
        };
        let records = || Records::new([OsStr::new("v1")], &[], cuno_core::NameCase::Insensitive);
        let back = |path: &Path| {
            std::fs::File::options()
                .write(true)
                .open(path)
                .unwrap()
                .set_modified(std::time::SystemTime::now() - Duration::from_secs(3600))
                .unwrap();
        };
        // The link as last recorded, reading the object and the library.
        let recorded = || {
            for (path, text) in [(&object, "obj 1"), (&library, "lib 1"), (&exe, "exe")] {
                std::fs::write(path, text).unwrap();
                back(path);
            }
            records()
                .record(
                    &link,
                    &[object.clone(), library.clone()],
                    &[],
                    std::time::SystemTime::now(),
                )
                .unwrap();
            std::fs::write(&ilk, "ilk").unwrap();
        };
        let graph = Graph {
            steps: vec![link.clone()],
        };
        let ran = |edit: &dyn Fn()| {
            recorded();
            edit();
            let seen = Sees(ilk.clone(), Mutex::new(Vec::new()));
            let result = execute(
                &graph,
                (&Env::default(), &Env::default()),
                root,
                1,
                &seen,
                Some(&records()),
                &mut |_| {},
            );
            (result.is_ok(), seen.1.into_inner().unwrap())
        };
        let changed = |path: &PathBuf, text: &str| {
            std::fs::write(path, text).unwrap();
            back(path);
        };
        assert_eq!(
            ran(&|| changed(&object, "obj 2")),
            (true, vec![true]),
            "an object"
        );
        assert_eq!(
            ran(&|| changed(&library, "lib 2")),
            (true, vec![false]),
            "a library"
        );
        let state = crate::state::state_path(&exe);
        assert_eq!(
            ran(&|| {
                changed(&object, "obj 3");
                std::fs::remove_file(&state).unwrap();
            }),
            (true, vec![false]),
            "no record"
        );
        assert_eq!(
            ran(&|| {
                changed(&object, "obj 4");
                std::fs::write(&state, "not a record").unwrap();
            }),
            (true, vec![false]),
            "an unreadable record"
        );
        let (ok, seen) = ran(&|| {
            changed(&library, "lib 3");
            std::fs::remove_file(&ilk).unwrap();
            std::fs::create_dir(&ilk).unwrap();
        });
        assert!(!ok && seen.is_empty(), "a .ilk that cannot be removed");
    }

    /// `SystemSpawner` starts a step at the priority it holds: below
    /// normal for `Low`, normal for `Normal` (`docs/en/specs/build.md`,
    /// "Parallelism and priority").
    ///
    /// Mutation: leave the priority off the command in
    /// `cuno_core::program::start`; this test fails.
    #[test]
    fn the_system_spawner_starts_a_step_at_its_priority() {
        #[cfg(windows)]
        cuno_core::priority::raise_to_normal_for_tests();
        use cuno_core::priority::Priority;
        let (program, args, low, normal) = if cfg!(windows) {
            (
                "powershell",
                vec![
                    "-NoProfile",
                    "-Command",
                    "(Get-Process -Id $PID).PriorityClass",
                ],
                "BelowNormal".to_owned(),
                "Normal".to_owned(),
            )
        } else {
            // The test runner may itself be niced: `Normal` is its own value,
            // `Low` 10 or its own where that is further.
            let own = std::process::Command::new("sh")
                .args(["-c", "ps -o nice= -p $$"])
                .output()
                .unwrap();
            let own: i32 = String::from_utf8_lossy(&own.stdout).trim().parse().unwrap();
            (
                "sh",
                vec!["-c", "ps -o nice= -p $$"],
                own.max(10).to_string(),
                own.to_string(),
            )
        };
        let step = Step {
            program: PathBuf::from(program),
            args: args
                .into_iter()
                .map(OsStr::new)
                .map(OsStr::to_owned)
                .collect(),
            ..step("x", &[])
        };
        let cwd = std::env::current_dir().unwrap();
        let ran = |priority| {
            let out = SystemSpawner { priority }
                .run(&step, &Env::from_process(), &cwd)
                .unwrap();
            String::from_utf8_lossy(&out.stdout).trim().to_owned()
        };
        assert_eq!(ran(Priority::Low), low);
        assert_eq!(ran(Priority::Normal), normal);
    }

    /// A step that takes every slot is judged by its command as planned:
    /// the job count it is run with is no part of it, so a build with
    /// another `-j` finds it up to date.
    ///
    /// Mutation: record the step as it was run, with the count; this test
    /// fails.
    #[test]
    fn a_whole_machine_step_s_job_count_is_not_its_command() {
        let (dir, graph, spawner) = compile_case(Box::new(|| {}));
        let root = dir.path();
        let chain = Graph {
            steps: vec![Step {
                whole_machine: Some("--parallel".into()),
                incremental: None,
                ..graph.steps[0].clone()
            }],
        };
        let at = |jobs: usize| {
            let records = Records::new([OsStr::new("v1")], &[], cuno_core::NameCase::Insensitive);
            let mut up_to_date = false;
            execute(
                &chain,
                (&Env::default(), &Env::default()),
                root,
                jobs,
                &spawner,
                Some(&records),
                &mut |event| up_to_date |= matches!(event, Event::UpToDate(_)),
            )
            .unwrap();
            up_to_date
        };
        assert!(!at(2));
        assert!(at(4), "another -j ran it again");
    }

    /// A step another step waits for leaves its output's stamp known to the
    /// build once it succeeds, before the waiting step runs, so the waiting
    /// step's record does not hash it again; the output of a step nothing
    /// waits for is not hashed (#869).
    ///
    /// Mutations:
    /// - do not call `produced` after a step succeeds
    /// - call it for every step that succeeds, waited for or not
    ///
    /// Each makes this test fail.
    #[test]
    fn only_an_output_a_later_step_waits_for_is_hashed_when_written() {
        let records = std::sync::Arc::new(Records::new(
            [OsStr::new("v1")],
            &[],
            cuno_core::NameCase::Insensitive,
        ));
        // Whether the object was known when the link ran, before the
        // link's own record could hash it.
        let known_at_link = std::sync::Arc::new(Mutex::new(Vec::new()));
        let object: std::sync::Arc<Mutex<PathBuf>> = Default::default();
        let during = {
            let (records, known_at_link, object) =
                (records.clone(), known_at_link.clone(), object.clone());
            Box::new(move || {
                let object = object.lock().unwrap().clone();
                known_at_link.lock().unwrap().push(records.knows(&object));
            })
        };
        let (dir, graph, spawner) = compile_case(during);
        let compile = graph.steps[0].clone();
        *object.lock().unwrap() = compile.output.clone();
        let link = Step {
            kind: StepKind::Link { bin: "app".into() },
            output: dir.path().join("app.exe"),
            headers: None,
            reads: Vec::new(),
            after: vec![0],
            ..compile.clone()
        };
        let chain = Graph {
            steps: vec![compile, link.clone()],
        };
        execute(
            &chain,
            (&Env::default(), &Env::default()),
            dir.path(),
            1,
            &spawner,
            Some(&records),
            &mut |_| {},
        )
        .unwrap();
        // The compile, then the link.
        assert_eq!(*known_at_link.lock().unwrap(), [false, true]);
        assert!(!records.knows(&link.output), "the executable was hashed");
    }

    /// A step that fails leaves its output unhashed, even one another step
    /// waits for: what it left behind is not what a later build may trust.
    ///
    /// Mutation: call `produced` whether the step succeeded or not; this
    /// test fails.
    #[test]
    fn a_failed_step_s_output_is_not_hashed() {
        let (dir, graph, spawner) = compile_case(Box::new(|| {}));
        spawner.fail.store(true, Ordering::SeqCst);
        let compile = graph.steps[0].clone();
        let chain = Graph {
            steps: vec![
                compile.clone(),
                Step {
                    kind: StepKind::Link { bin: "app".into() },
                    output: dir.path().join("app.exe"),
                    headers: None,
                    reads: Vec::new(),
                    after: vec![0],
                    ..compile.clone()
                },
            ],
        };
        let records = Records::new([OsStr::new("v1")], &[], cuno_core::NameCase::Insensitive);
        let _ = execute(
            &chain,
            (&Env::default(), &Env::default()),
            dir.path(),
            1,
            &spawner,
            Some(&records),
            &mut |_| {},
        );
        assert!(compile.output.is_file(), "the compile wrote nothing");
        assert!(!records.knows(&compile.output));
    }

    fn build(root: &Path, graph: &Graph, spawner: &Compiles) -> Result<(), Failed> {
        let records = Records::new([OsStr::new("v1")], &[], cuno_core::NameCase::Insensitive);
        execute(
            graph,
            (&Env::default(), &Env::default()),
            root,
            1,
            spawner,
            Some(&records),
            &mut |_| {},
        )
    }

    /// A source saved just before its step starts, with a time finer than
    /// a second, is recorded: the build right after an edit leaves nothing
    /// to compile on the next one (`docs/en/specs/build.md`, "Deciding what
    /// changed"). The time is set half a second back rather than left to
    /// the write, since a clock that ticks coarsely can stamp the source and
    /// the start probe alike, which counts as during the step.
    ///
    /// Mutation: judge inputs by cuno's clock less two seconds, without the
    /// start probe; this test fails.
    #[test]
    fn a_source_saved_just_before_its_step_is_recorded() {
        let (root, graph, spawner) = compile_case(Box::new(|| {}));
        let root = root.path();
        let source = root.join("a.cpp");
        std::fs::write(&source, "int aa;").unwrap();
        let mut saved = std::time::SystemTime::now() - Duration::from_millis(500);
        if saved
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .subsec_nanos()
            == 0
        {
            saved -= Duration::from_millis(1);
        }
        (std::fs::File::options().write(true).open(&source).unwrap())
            .set_modified(saved)
            .unwrap();
        assert_eq!(build(root, &graph, &spawner), Ok(()));
        assert_eq!(build(root, &graph, &spawner), Ok(()));
        assert_eq!(spawner.runs.load(Ordering::SeqCst), 1);
    }

    /// With records, a step that succeeded is skipped until its source or a
    /// header it read changes; a step that fails is not recorded, so it runs
    /// again even with nothing changed. Each edit changes the file's size: an
    /// edit made within the file system's timestamp resolution that keeps the
    /// size is one the records do not see (`build.md`, "Deciding what
    /// changed"), and the test would then depend on the clock.
    ///
    /// Mutations:
    /// - record a failed step
    /// - skip forgetting the record before a run
    /// - leave the headers or the source out of what is recorded
    /// - take a relative header from the directory cuno runs in
    ///
    /// Each makes this test fail.
    #[test]
    fn records_skip_what_succeeded_and_rerun_what_changed_or_failed() {
        let (root, graph, spawner) = compile_case(Box::new(|| {}));
        let root = root.path();
        assert_eq!(build(root, &graph, &spawner), Ok(()));
        assert_eq!(build(root, &graph, &spawner), Ok(()));
        assert_eq!(spawner.runs.load(Ordering::SeqCst), 1);

        std::fs::write(&spawner.header, "#define BB").unwrap();
        assert_eq!(build(root, &graph, &spawner), Ok(()));
        assert_eq!(spawner.runs.load(Ordering::SeqCst), 2);
        std::fs::write(root.join("a.cpp"), "int bb;").unwrap();
        assert_eq!(build(root, &graph, &spawner), Ok(()));
        assert_eq!(spawner.runs.load(Ordering::SeqCst), 3);

        std::fs::write(root.join("a.cpp"), "int ccc;").unwrap();
        spawner.fail.store(true, Ordering::SeqCst);
        assert_eq!(
            build(root, &graph, &spawner),
            Err(Failed(vec![FailedStep::own(0)]))
        );
        // Nothing changed since the failure, and it still runs.
        spawner.fail.store(false, Ordering::SeqCst);
        assert_eq!(build(root, &graph, &spawner), Ok(()));
        assert_eq!(spawner.runs.load(Ordering::SeqCst), 5);
    }

    /// An up-to-date step whose record says no output was saved shows
    /// nothing, and its saved output is not read: a file left where it
    /// would be is not shown. One whose record has saved output shows it
    /// again (#1054).
    ///
    /// Mutations:
    /// - read and show the saved output whatever the record says
    /// - never show it
    ///
    /// Each makes this test fail.
    #[test]
    fn saved_output_is_read_only_when_the_record_has_some() {
        let (root, graph, spawner) = compile_case(Box::new(|| {}));
        let root = root.path();
        assert_eq!(build(root, &graph, &spawner), Ok(()));
        let output = &graph.steps[0].output;
        let [state, printed, _] = crate::state::kept_beside(output);
        std::fs::write(&printed, "kept warning").unwrap();
        let replayed = || {
            let records = Records::new([OsStr::new("v1")], &[], cuno_core::NameCase::Insensitive);
            let mut replayed = Vec::new();
            let result = execute(
                &graph,
                (&Env::default(), &Env::default()),
                root,
                1,
                &spawner,
                Some(&records),
                &mut |event| {
                    if let Event::Replayed(_, shown) = event {
                        replayed.push(String::from_utf8_lossy(shown).into_owned());
                    }
                },
            );
            assert_eq!(result, Ok(()));
            replayed
        };
        // The compile printed nothing, so its record says so.
        assert_eq!(replayed(), Vec::<String>::new());
        // A record with saved output, as one whose step printed.
        let text = std::fs::read_to_string(&state).unwrap();
        std::fs::write(&state, text.replace("\nno-output\n", "\n")).unwrap();
        assert_eq!(replayed(), ["kept warning"]);
        assert_eq!(spawner.runs.load(Ordering::SeqCst), 1, "it was up to date");
    }

    /// A source saved while its compile runs leaves the step unrecorded, so
    /// the next build compiles what is now there. The compile goes on for
    /// longer than the margin after the save, so the test holds when the start
    /// is read, not only the margin.
    ///
    /// Mutation: take the inputs' stamps without the step's start time, or
    /// read the start after the compile; this test fails.
    #[test]
    fn a_source_saved_during_its_compile_is_compiled_again() {
        let saved = std::sync::Arc::new(Mutex::new(None::<PathBuf>));
        let during = {
            let saved = saved.clone();
            Box::new(move || {
                if let Some(source) = saved.lock().unwrap().take() {
                    std::thread::sleep(Duration::from_millis(20));
                    std::fs::write(source, "int saved;").unwrap();
                    std::thread::sleep(Duration::from_millis(2_200));
                }
            })
        };
        let (root, graph, spawner) = compile_case(during);
        *saved.lock().unwrap() = Some(root.path().join("a.cpp"));
        assert_eq!(build(root.path(), &graph, &spawner), Ok(()));
        assert_eq!(build(root.path(), &graph, &spawner), Ok(()));
        assert_eq!(spawner.runs.load(Ordering::SeqCst), 2);
    }

    /// A source saved at any moment while its compile runs, from the moment
    /// it starts on, is caught by the start probe: the next build compiles
    /// it again. The moment is swept, as a race passes or fails by timing
    /// (`docs/en/specs/build.md`, "Deciding what changed").
    ///
    /// Mutation: make the start probe after the step has run; this test
    /// fails.
    #[test]
    fn a_source_saved_at_any_moment_of_its_compile_is_caught() {
        for delay in [0, 1, 2, 5, 10] {
            let saved = std::sync::Arc::new(Mutex::new(None::<PathBuf>));
            let during = {
                let saved = saved.clone();
                Box::new(move || {
                    if let Some(source) = saved.lock().unwrap().take() {
                        std::thread::sleep(Duration::from_millis(delay));
                        std::fs::write(source, "int saved;").unwrap();
                    }
                })
            };
            let (root, graph, spawner) = compile_case(during);
            *saved.lock().unwrap() = Some(root.path().join("a.cpp"));
            assert_eq!(build(root.path(), &graph, &spawner), Ok(()));
            assert_eq!(build(root.path(), &graph, &spawner), Ok(()));
            assert_eq!(spawner.runs.load(Ordering::SeqCst), 2, "{delay} ms");
        }
    }

    /// A step with no jobs to run on still runs: `jobs` of 0 is taken as 1.
    ///
    /// Mutation: take 0 as given; this test fails.
    #[test]
    fn no_jobs_is_one_job() {
        let fake = Fake::default();
        let (result, _) = run(
            &Graph {
                steps: vec![step("cl", &[])],
            },
            0,
            &fake,
        );
        assert_eq!(result, Ok(()));
        assert_eq!(*fake.started.lock().unwrap(), ["cl"]);
    }

    /// A check that passes leaves its stamp, the file a later build judges it
    /// up to date by; one that fails leaves none, so it runs again. (`Fake`
    /// fails a program whose name contains `bad`.)
    ///
    /// Mutation: write no stamp, or write it whether the check passed or not;
    /// this test fails.
    #[test]
    fn a_passing_check_leaves_its_stamp() {
        let dir = tempfile::tempdir().unwrap();
        let check = |program: &str| Step {
            kind: StepKind::Check {
                source: PathBuf::from("a.cpp"),
            },
            output: dir.path().join(format!("obj/{program}.check")),
            ..step(program, &[])
        };
        let graph = Graph {
            steps: vec![check("fast"), check("fast-bad")],
        };
        let (result, _) = run(&graph, 1, &Fake::default());
        assert_eq!(result, Err(Failed(vec![FailedStep::own(1)])));
        assert_eq!(std::fs::read(&graph.steps[0].output).unwrap(), b"");
        assert!(!graph.steps[1].output.exists());
    }
}

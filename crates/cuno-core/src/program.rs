//! Starting a program cuno built: what `cuno run` and the test runner both
//! decide the same way (`docs/en/specs/architecture.md`, "What goes in
//! `cuno-core`"). How its standard streams are handled is the caller's:
//! `cuno run` leaves them connected, the test runner captures them. Build
//! steps and tools are started by [`start`], which decides all of it.

use std::ffi::OsString;
use std::path::Path;
use std::process::{Child, Command, Stdio};

use crate::priority::Priority;

use crate::{Env, HostOs};

/// `env`'s `PATH` with `dir` put first, joined with `host`'s separator
/// (`;` on Windows, `:` elsewhere), the rest kept as it is: how a Windows
/// program cuno runs finds a DLL in `dir`, such as a sanitizer runtime's or
/// a shared dependency's (`docs/en/specs/build.md`, "Sanitizers";
/// `docs/en/specs/dependencies.md`, "Building together with
/// dependencies"). With no `PATH`, `dir` alone.
pub fn path_with_first(env: &Env, dir: &Path, host: HostOs) -> OsString {
    let separator = match host {
        HostOs::Windows => ";",
        HostOs::Linux | HostOs::Macos | HostOs::Other(_) => ":",
    };
    let mut path = OsString::from(dir);
    if let Some(rest) = env.get("PATH") {
        path.push(separator);
        path.push(rest);
    }
    path
}

/// The command that runs `exe` with `args`: with exactly the variables of
/// `env`, the environment cuno was given rather than the compiler's, and
/// the project `root` as its working directory (`docs/en/specs/commands.md`,
/// "`cuno run`"; `docs/en/specs/testing.md`, "Execution").
pub fn command(exe: &Path, args: &[OsString], env: &Env, root: &Path) -> Command {
    let mut command = Command::new(exe);
    command
        .args(args)
        .env_clear()
        .envs(env.vars())
        .current_dir(root);
    command
}

/// Starts `command`, a build step or a tool, as cuno starts every one of
/// them: at `priority`, with exactly the variables of `env`, its stdin
/// closed and its stdout and stderr piped to cuno, and tied to cuno until
/// the returned [`EndsWithCuno`] is dropped (`docs/en/specs/build.md`,
/// "Parallelism and priority"). The program, its arguments and its working
/// directory are the caller's.
pub fn start(
    command: &mut Command,
    env: &Env,
    priority: Priority,
) -> std::io::Result<(Child, EndsWithCuno)> {
    priority.apply(command);
    let child = command
        .env_clear()
        .envs(env.vars())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let tied = EndsWithCuno::of(&child);
    Ok((child, tied))
}

/// `path` as cuno shows a program it runs: relative to `cwd` when it lies
/// there, as it is otherwise.
pub fn shown<'a>(path: &'a Path, cwd: &Path) -> &'a Path {
    path.strip_prefix(cwd).unwrap_or(path)
}

/// The Windows exit codes cuno names, crashes and DLLs that failed to
/// load, and their names (`docs/en/specs/commands.md`, "`cuno run`").
/// The first seven were seen from programs built with MSVC; the rest are
/// taken from their NTSTATUS definitions.
const NAMED_EXIT_CODES: [(u32, &str); 12] = [
    (0xC000_0005, "access violation"),
    (0xC000_00FD, "stack overflow"),
    (0xC000_0094, "integer division by zero"),
    (0xC000_0095, "integer overflow"),
    (0xC000_0374, "heap corruption"),
    (0xC000_0409, "fail fast"),
    (0x8000_0003, "breakpoint"),
    (0xC000_001D, "illegal instruction"),
    (0xC000_0096, "privileged instruction"),
    (0xC000_0135, "DLL not found"),
    (0xC000_0139, "entry point not found"),
    (0xC000_0142, "DLL initialization failed"),
];

/// The name of what a program's exit `code` means, if it is one cuno
/// names. Every named code is negative as an `i32`, as Windows' codes for
/// a crash are. Any other code has no name, `3` among them: an MSVC Debug
/// build's `abort()` ends with it, and so does `exit(3)` (`commands.md`,
/// "`cuno run`").
pub fn exit_code_name(code: i32) -> Option<&'static str> {
    NAMED_EXIT_CODES
        .iter()
        .find(|(c, _)| *c == code as u32)
        .map(|(_, name)| *name)
}

/// How a program cuno ran terminated: it exited with a code, or a signal,
/// which only Unix has, killed it. Not to be confused with how a test
/// reported its end (`cuno_test::record::Ending`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Termination {
    /// It exited with this code.
    Exited(i32),
    /// The signal with this number killed it.
    Signaled(i32),
}

impl Termination {
    /// How the process whose `status` this is terminated.
    pub fn of(status: std::process::ExitStatus) -> Termination {
        match status.code() {
            Some(code) => Termination::Exited(code),
            None => signal_of(status),
        }
    }

    /// The exit code cuno itself ends with for it: the program's code, or
    /// 128 + the signal's number, as a shell gives (`commands.md`, "Exit
    /// codes").
    pub fn exit_code(self) -> i32 {
        match self {
            Termination::Exited(code) => code,
            Termination::Signaled(n) => 128 + n,
        }
    }
}

/// The signal that ended a process with no exit code.
#[cfg(unix)]
fn signal_of(status: std::process::ExitStatus) -> Termination {
    use std::os::unix::process::ExitStatusExt;
    // A process that was waited for to its end has either a code or a
    // signal; a stopped one is never waited for here, so the 0 is never
    // reached.
    Termination::Signaled(status.signal().unwrap_or(0))
}

/// Never called: Windows has no signals, and every status there has an
/// exit code. It returns failure only so that the function is total.
#[cfg(not(unix))]
fn signal_of(_: std::process::ExitStatus) -> Termination {
    Termination::Exited(1)
}

/// The signals cuno names, by their number on Linux for x86-64 and arm64,
/// the Linux cuno supports (`commands.md`, "Exit codes").
const LINUX_SIGNALS: [(i32, &str); 9] = [
    (2, "SIGINT"),
    (4, "SIGILL"),
    (5, "SIGTRAP"),
    (6, "SIGABRT"),
    (7, "SIGBUS"),
    (8, "SIGFPE"),
    (9, "SIGKILL"),
    (11, "SIGSEGV"),
    (15, "SIGTERM"),
];

/// The same nine by their number on macOS, where `SIGBUS` is 10.
const MACOS_SIGNALS: [(i32, &str); 9] = [
    (2, "SIGINT"),
    (4, "SIGILL"),
    (5, "SIGTRAP"),
    (6, "SIGABRT"),
    (10, "SIGBUS"),
    (8, "SIGFPE"),
    (9, "SIGKILL"),
    (11, "SIGSEGV"),
    (15, "SIGTERM"),
];

/// The name of signal `n`, if cuno names it here (`commands.md`, "Exit
/// codes"): on Linux and macOS, nine of them, each by that system's number;
/// any other number, or another system, has no name and is shown as a
/// number.
pub fn signal_name(n: i32) -> Option<&'static str> {
    let signals: &[(i32, &str)] = if cfg!(target_os = "linux") {
        &LINUX_SIGNALS
    } else if cfg!(target_os = "macos") {
        &MACOS_SIGNALS
    } else {
        return None;
    };
    signals.iter().find(|(s, _)| *s == n).map(|(_, name)| *name)
}

/// What a program run under a time limit did ([`output_within`]).
#[derive(Debug)]
pub struct Limited {
    /// How it ended. Past the limit, how it ended once it was stopped.
    pub status: std::process::ExitStatus,
    /// What it wrote to stdout, up to when it and what it started ended.
    pub stdout: Vec<u8>,
    /// What it wrote to stderr, likewise.
    pub stderr: Vec<u8>,
    /// Whether the limit passed and it was stopped.
    pub timed_out: bool,
}

/// How long the output of a program that has ended is waited for once
/// everything it started has been ended too: only what escaped that (a
/// process that left the group or the job) can still hold it open.
const OUTPUT_GRACE: std::time::Duration = std::time::Duration::from_secs(2);

/// Runs `command` with no standard input and its output captured, like
/// [`Command::output`], stopping it once `limit` has passed: the program
/// and every program it started, so that none is left running or holding
/// the output open (`docs/en/specs/testing.md`, "Execution", the time
/// limit). What it started and left behind is ended when it ends, too. On
/// Windows they are put in a job object and the job is ended; on Linux and
/// macOS the program starts a process group of its own and the group is
/// killed, and [`end_running`] ends every such group at once. With no
/// limit, or one too far to reach, it waits as long as the program runs.
pub fn output_within(
    command: &mut Command,
    limit: Option<std::time::Duration>,
) -> std::io::Result<Limited> {
    use std::io::Read;
    use std::process::Stdio;
    use std::sync::{Arc, Mutex, mpsc};
    use std::time::{Duration, Instant};

    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(command, 0);
    let mut child = command.spawn()?;
    let tree = Tree::of(&child);
    // Each pipe drained on its own thread into a buffer of its own, so a
    // program that fills one cannot stall, and what was read is kept even
    // when something escaped the tree and holds the pipe open.
    let drain = |pipe: Option<Box<dyn Read + Send>>| {
        let bytes = Arc::new(Mutex::new(Vec::new()));
        let (done, finished) = mpsc::channel::<()>();
        let into = Arc::clone(&bytes);
        std::thread::spawn(move || {
            if let Some(mut pipe) = pipe {
                let mut chunk = [0u8; 8192];
                while let Ok(n) = pipe.read(&mut chunk) {
                    if n == 0 {
                        break;
                    }
                    into.lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .extend_from_slice(&chunk[..n]);
                }
            }
            let _ = done.send(());
        });
        (bytes, finished)
    };
    let stdout = drain(child.stdout.take().map(|p| Box::new(p) as _));
    let stderr = drain(child.stderr.take().map(|p| Box::new(p) as _));
    // A limit beyond what the clock can represent means no limit.
    let deadline = limit.and_then(|limit| Instant::now().checked_add(limit));
    let mut timed_out = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {}
            Err(e) => {
                tree.end(&mut child);
                let _ = child.wait();
                return Err(e);
            }
        }
        if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
            timed_out = true;
            tree.end(&mut child);
            break child.wait()?;
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    // The program has ended: what it started and left behind belongs to no
    // test now, and would hold the output open.
    tree.end(&mut child);
    let grace = Instant::now() + OUTPUT_GRACE;
    let take = |(bytes, finished): (Arc<Mutex<Vec<u8>>>, mpsc::Receiver<()>)| {
        let _ = finished.recv_timeout(grace.saturating_duration_since(Instant::now()));
        std::mem::take(&mut *bytes.lock().unwrap_or_else(|e| e.into_inner()))
    };
    Ok(Limited {
        status,
        stdout: take(stdout),
        stderr: take(stderr),
        timed_out,
    })
}

/// Ends every process group [`output_within`] has started and not yet
/// finished with, and what is in them: for cuno to call when it is told to
/// stop (Ctrl+C, `SIGTERM`), as the groups do not get the terminal's
/// signal themselves. On Windows there is nothing to do: the console's
/// Ctrl+C reaches the tests, and their job objects end everything in them
/// when cuno exits.
pub fn end_running() {
    #[cfg(unix)]
    for group in running().lock().unwrap_or_else(|e| e.into_inner()).iter() {
        let _ = rustix::process::kill_process_group(*group, rustix::process::Signal::KILL);
    }
}

/// The process groups started and not yet finished with.
#[cfg(unix)]
fn running() -> &'static std::sync::Mutex<Vec<rustix::process::Pid>> {
    static RUNNING: std::sync::Mutex<Vec<rustix::process::Pid>> = std::sync::Mutex::new(Vec::new());
    &RUNNING
}

/// A build step tied to cuno while it runs (`docs/en/specs/build.md`,
/// "Parallelism and priority"). On Windows the step is put in a job object
/// of its own that ends everything in it if cuno ends first, however cuno
/// ends. On Linux and macOS the step stays in cuno's process group, so the
/// terminal's Ctrl+C, Ctrl+Z and Ctrl+\ reach it as before, and it is known
/// to `forward_stop` while it runs, for the signals that reach cuno alone
/// (`SIGTERM`, `SIGHUP`); a `SIGKILL` of cuno leaves it (#1171). Held until
/// the step has been waited for. Dropped, it lets go without ending
/// anything: what the step left running on purpose (MSVC's `mspdbsrv.exe`
/// under `/Zi`, a compiler cache's server), which other steps and other
/// builds may share, keeps running as it did before.
pub struct EndsWithCuno {
    #[cfg(windows)]
    job: windows_sys::Win32::Foundation::HANDLE,
    /// The step's process, known to `forward_stop` until dropped.
    #[cfg(unix)]
    pid: rustix::process::Pid,
}

impl EndsWithCuno {
    /// Ties `child` to cuno. A job that cannot be made or joined leaves the
    /// step running as before, untied.
    #[allow(unsafe_code)]
    pub fn of(child: &std::process::Child) -> EndsWithCuno {
        #[cfg(windows)]
        {
            use std::os::windows::io::AsRawHandle;
            use windows_sys::Win32::System::JobObjects::{
                AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            };
            // SAFETY: a fresh unnamed job with default security; the
            // handles passed are the job's and `child`'s own, both open.
            unsafe {
                let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                if !job.is_null() {
                    set_limits(job, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE);
                    AssignProcessToJobObject(job, child.as_raw_handle());
                }
                EndsWithCuno { job }
            }
        }
        #[cfg(unix)]
        {
            let pid = rustix::process::Pid::from_child(child);
            steps().lock().unwrap_or_else(|e| e.into_inner()).push(pid);
            EndsWithCuno { pid }
        }
        #[cfg(not(any(windows, unix)))]
        {
            let _ = child;
            EndsWithCuno {}
        }
    }
}

#[cfg(unix)]
impl Drop for EndsWithCuno {
    fn drop(&mut self) {
        steps()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|pid| *pid != self.pid);
    }
}

/// The build steps running now, by process id.
#[cfg(unix)]
fn steps() -> &'static std::sync::Mutex<Vec<rustix::process::Pid>> {
    static STEPS: std::sync::Mutex<Vec<rustix::process::Pid>> = std::sync::Mutex::new(Vec::new());
    &STEPS
}

/// A signal that told cuno to stop and reached cuno alone.
#[cfg(unix)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    /// `SIGTERM`: `kill`, an IDE's stop button.
    Terminate,
    /// `SIGHUP`: the terminal closed.
    HangUp,
}

/// Passes `stop` on to the build steps running now, as the terminal passes
/// Ctrl+C on to a whole process group (`docs/en/specs/build.md`,
/// "Parallelism and priority"). When cuno leads its process group, the
/// signal goes to the group, which holds the steps and what they started,
/// and a Ninja in it passes it on to its own jobs; cuno itself, in the
/// group too, is already stopping. Otherwise the group is its parent's, a
/// script's, and is not signalled: the steps alone are, and what they
/// started may be left.
#[cfg(unix)]
pub fn forward_stop(stop: Stop) {
    use rustix::process::{Signal, getpgrp, getpid, kill_process, kill_process_group};
    let signal = match stop {
        Stop::Terminate => Signal::TERM,
        Stop::HangUp => Signal::HUP,
    };
    if getpgrp() == getpid() {
        let _ = kill_process_group(getpgrp(), signal);
        return;
    }
    for pid in steps().lock().unwrap_or_else(|e| e.into_inner()).iter() {
        let _ = kill_process(*pid, signal);
    }
}

#[cfg(windows)]
impl Drop for EndsWithCuno {
    /// The kill-on-close limit is taken off before the handle is closed, so
    /// that closing it ends nothing.
    #[allow(unsafe_code)]
    fn drop(&mut self) {
        if !self.job.is_null() {
            // SAFETY: the job's own handle, open until here and closed once.
            unsafe {
                set_limits(self.job, 0);
                windows_sys::Win32::Foundation::CloseHandle(self.job);
            }
        }
    }
}

/// Sets `job`'s basic limits to `flags`.
#[cfg(windows)]
#[allow(unsafe_code)]
unsafe fn set_limits(job: windows_sys::Win32::Foundation::HANDLE, flags: u32) {
    use windows_sys::Win32::System::JobObjects::{
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        SetInformationJobObject,
    };
    // SAFETY: the caller's open job handle, and a structure of the size given.
    unsafe {
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags = flags;
        SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            std::ptr::from_ref(&info).cast(),
            u32::try_from(std::mem::size_of_val(&info)).unwrap_or(u32::MAX),
        );
    }
}

/// A program and what it starts, to be ended together.
#[cfg(windows)]
struct Tree {
    /// The job object it was put in, or null when that failed: then only
    /// the program itself is ended.
    job: windows_sys::Win32::Foundation::HANDLE,
}

#[cfg(windows)]
impl Tree {
    /// A job object holding `child`, ending everything in it when it is
    /// closed, so that what is left is ended even if cuno is. What `child`
    /// starts after this is in it too; what it started in the instructions
    /// before is not, which nothing short of starting it suspended could
    /// close.
    #[allow(unsafe_code)]
    fn of(child: &std::process::Child) -> Tree {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
            SetInformationJobObject,
        };
        // SAFETY: a fresh unnamed job with default security; the handles
        // passed are the job's and `child`'s own, both open.
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() {
                return Tree { job };
            }
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                std::ptr::from_ref(&info).cast(),
                u32::try_from(std::mem::size_of_val(&info)).unwrap_or(u32::MAX),
            );
            AssignProcessToJobObject(job, child.as_raw_handle());
            Tree { job }
        }
    }

    /// Ends the program and everything in its job, now: the output is read
    /// to its end only once nothing holds it open.
    #[allow(unsafe_code)]
    fn end(&self, child: &mut std::process::Child) {
        if !self.job.is_null() {
            // SAFETY: the job's own handle, open until `drop`.
            unsafe {
                windows_sys::Win32::System::JobObjects::TerminateJobObject(self.job, 1);
            }
        }
        let _ = child.kill();
    }
}

#[cfg(windows)]
impl Drop for Tree {
    #[allow(unsafe_code)]
    fn drop(&mut self) {
        if !self.job.is_null() {
            // SAFETY: the job's own handle, closed once.
            unsafe {
                windows_sys::Win32::Foundation::CloseHandle(self.job);
            }
        }
    }
}

/// A program and what it starts, to be ended together: the process group
/// it leads, known to [`end_running`] while it lasts.
#[cfg(unix)]
struct Tree {
    group: rustix::process::Pid,
}

#[cfg(unix)]
impl Tree {
    fn of(child: &std::process::Child) -> Tree {
        let group = rustix::process::Pid::from_child(child);
        running()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(group);
        Tree { group }
    }

    /// Kills the whole group. Once the program has been waited for, its id
    /// could in principle name another group; the group lives on while any
    /// process is left in it, which is what this ends.
    fn end(&self, child: &mut std::process::Child) {
        let _ = rustix::process::kill_process_group(self.group, rustix::process::Signal::KILL);
        let _ = child.kill();
    }
}

#[cfg(unix)]
impl Drop for Tree {
    fn drop(&mut self) {
        running()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|group| *group != self.group);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A started step or tool sees exactly the variables it is given, not
    /// cuno's, and what it prints comes back on the pipes.
    ///
    /// Mutation: leave out `env_clear` or `envs`, or let stdout through to
    /// cuno's own; this test fails.
    #[test]
    fn a_start_gives_exactly_the_environment_and_pipes_the_output() {
        use std::io::Read;
        let (mut command, pairs): (Command, Vec<(OsString, OsString)>) = if cfg!(windows) {
            let mut c = Command::new(std::env::var_os("ComSpec").expect("ComSpec on Windows"));
            c.args(["/d", "/c", "set"]);
            let root = std::env::var_os("SystemRoot").expect("SystemRoot on Windows");
            (c, vec![("SystemRoot".into(), root)])
        } else {
            (Command::new("/usr/bin/env"), Vec::new())
        };
        let mut pairs = pairs;
        pairs.push(("CUNO_START_PROBE".into(), "given".into()));
        let env = Env::from_pairs(pairs, crate::NameCase::host());
        // A variable of this process the child must not see.
        assert!(std::env::var_os("PATH").is_some());
        let (mut child, _tied) = start(&mut command, &env, Priority::Normal).unwrap();
        let mut out = String::new();
        child
            .stdout
            .take()
            .expect("piped")
            .read_to_string(&mut out)
            .unwrap();
        assert!(child.wait().unwrap().success());
        assert!(out.contains("CUNO_START_PROBE=given"), "{out}");
        assert!(
            !out.lines()
                .any(|l| l.to_ascii_uppercase().starts_with("PATH=")),
            "{out}"
        );
    }

    /// The directory goes first on `PATH`, joined with the host's separator,
    /// and the rest is kept as it was; with no `PATH`, the directory alone.
    ///
    /// Mutation: join with `:` on Windows or `;` elsewhere, or put the
    /// directory last; this test fails.
    #[test]
    fn a_directory_goes_first_on_path_with_the_host_s_separator() {
        let env = |pairs: &[(&str, &str)]| {
            Env::from_pairs(
                pairs
                    .iter()
                    .map(|(n, v)| (OsString::from(n), OsString::from(v))),
                crate::NameCase::Sensitive,
            )
        };
        assert_eq!(
            path_with_first(
                &env(&[("PATH", "C:/a;relative")]),
                Path::new("C:/dll"),
                HostOs::Windows
            ),
            OsString::from("C:/dll;C:/a;relative")
        );
        assert_eq!(
            path_with_first(
                &env(&[("PATH", "/usr/bin")]),
                Path::new("/opt/dll"),
                HostOs::Linux
            ),
            OsString::from("/opt/dll:/usr/bin")
        );
        for host in [HostOs::Macos, HostOs::Other("freebsd")] {
            assert_eq!(
                path_with_first(&env(&[("PATH", "/usr/bin")]), Path::new("/opt/dll"), host),
                OsString::from("/opt/dll:/usr/bin"),
                "{host:?}"
            );
        }
        let empty = env(&[]);
        assert_eq!(
            path_with_first(&empty, Path::new("/opt/dll"), HostOs::Linux),
            OsString::from("/opt/dll")
        );
    }

    /// A program that runs about `seconds`, through a shell, so that the
    /// program the limit stops has one of its own below it.
    fn sleeper(seconds: u32) -> Command {
        if cfg!(windows) {
            let mut command = Command::new("cmd");
            command.args(["/c", &format!("ping -n {} 127.0.0.1", seconds + 1)]);
            command
        } else {
            let mut command = Command::new("sh");
            command.args(["-c", &format!("sleep {seconds}; echo done")]);
            command
        }
    }

    /// Past its limit a program is stopped and reported as timed out, at
    /// once rather than when it would have ended; one within its limit runs
    /// to its end.
    ///
    /// Mutation: never stop at the deadline, or report every program as
    /// timed out; this test fails.
    #[test]
    fn a_program_past_its_limit_is_stopped() {
        let started = std::time::Instant::now();
        let run = output_within(
            &mut sleeper(30),
            Some(std::time::Duration::from_millis(500)),
        )
        .unwrap();
        assert!(run.timed_out);
        assert!(!run.status.success());
        assert!(
            started.elapsed() < std::time::Duration::from_secs(10),
            "{:?}",
            started.elapsed()
        );
        let run = output_within(&mut sleeper(1), Some(std::time::Duration::from_secs(30))).unwrap();
        assert!(!run.timed_out && run.status.success(), "{run:?}");
        let run = output_within(&mut sleeper(1), None).unwrap();
        assert!(!run.timed_out && run.status.success(), "{run:?}");
    }

    /// A program that ends leaving behind a program it started, holding its
    /// output open, is not waited on: what it left is ended with it, and
    /// what it wrote is kept. A limit too far for the clock means no limit.
    ///
    /// Mutation: wait for the output without ending what is left; drop what
    /// was read when the pipe stays open; add the limit to the clock
    /// unchecked; this test fails.
    #[test]
    fn what_a_program_leaves_behind_ends_with_it() {
        let dir = tempfile::tempdir().unwrap();
        // Left behind: a program that writes a file after a few seconds.
        let mut command = if cfg!(windows) {
            let mut command = Command::new("cmd");
            command.args([
                "/c",
                "start /b cmd /c \"ping -n 5 127.0.0.1 > nul & echo x> late.txt\" & echo left",
            ]);
            command
        } else {
            let mut command = Command::new("sh");
            command.args(["-c", "(sleep 4; touch late.txt) & echo left"]);
            command
        };
        command.current_dir(dir.path());
        let started = std::time::Instant::now();
        let run = output_within(&mut command, None).unwrap();
        // Not even the grace given to what escaped the tree.
        assert!(started.elapsed() < OUTPUT_GRACE, "{:?}", started.elapsed());
        assert!(!run.timed_out, "{run:?}");
        assert!(
            String::from_utf8_lossy(&run.stdout).contains("left"),
            "{run:?}"
        );
        std::thread::sleep(std::time::Duration::from_secs(7));
        assert!(
            !dir.path().join("late.txt").exists(),
            "what the program left behind kept running"
        );
        let run = output_within(&mut sleeper(0), Some(std::time::Duration::MAX)).unwrap();
        assert!(!run.timed_out && run.status.success(), "{run:?}");
    }
    use crate::NameCase;
    use std::ffi::OsStr;

    /// Each code in the spec's table gets the name the table gives it. Any
    /// other code (`3`, Ctrl+C's `0xC000013A`, `-1`, or a code one bit away
    /// from a named one) gets no name.
    ///
    /// Mutation: drop or rename an entry, name `3`, or match codes on fewer
    /// bits; this test fails.
    #[test]
    fn a_named_exit_code_is_named_and_no_other() {
        let named: Vec<(u32, Option<&str>)> = [
            0xC000_0005u32,
            0xC000_00FD,
            0xC000_0094,
            0xC000_0095,
            0xC000_001D,
            0xC000_0096,
            0xC000_0374,
            0xC000_0409,
            0x8000_0003,
            0xC000_0135,
            0xC000_0139,
            0xC000_0142,
        ]
        .into_iter()
        .map(|c| (c, exit_code_name(c as i32)))
        .collect();
        assert_eq!(
            named,
            [
                (0xC000_0005, Some("access violation")),
                (0xC000_00FD, Some("stack overflow")),
                (0xC000_0094, Some("integer division by zero")),
                (0xC000_0095, Some("integer overflow")),
                (0xC000_001D, Some("illegal instruction")),
                (0xC000_0096, Some("privileged instruction")),
                (0xC000_0374, Some("heap corruption")),
                (0xC000_0409, Some("fail fast")),
                (0x8000_0003, Some("breakpoint")),
                (0xC000_0135, Some("DLL not found")),
                (0xC000_0139, Some("entry point not found")),
                (0xC000_0142, Some("DLL initialization failed")),
            ]
        );
        for code in [
            0u32,
            1,
            3,
            0xC000_013A,
            0xFFFF_FFFF,
            5,
            0x4000_0005,
            0x8000_0005,
            0xC000_0006,
            0x0000_0135,
            0xC000_0375,
        ] {
            let code = code as i32;
            assert_eq!(exit_code_name(code), None, "{code:#x}");
        }
    }

    /// On Linux and macOS the nine signals of the spec are named, each by
    /// that system's number (`SIGBUS` is 7 on Linux, 10 on macOS), and no
    /// other number is; elsewhere none is named.
    ///
    /// Mutations:
    /// - drop, rename or renumber an entry
    /// - name another number
    /// - give macOS Linux's numbers
    /// - name signals on another system
    ///
    /// Each makes this test fail.
    #[test]
    fn linux_and_macos_name_nine_signals() {
        let bus = if cfg!(target_os = "macos") { 10 } else { 7 };
        let names: Vec<_> = [2, 4, 5, 6, bus, 8, 9, 11, 15]
            .into_iter()
            .map(signal_name)
            .collect();
        if cfg!(any(target_os = "linux", target_os = "macos")) {
            assert_eq!(
                names,
                [
                    Some("SIGINT"),
                    Some("SIGILL"),
                    Some("SIGTRAP"),
                    Some("SIGABRT"),
                    Some("SIGBUS"),
                    Some("SIGFPE"),
                    Some("SIGKILL"),
                    Some("SIGSEGV"),
                    Some("SIGTERM"),
                ]
            );
        } else {
            assert!(names.iter().all(Option::is_none), "{names:?}");
        }
        let other_bus = if cfg!(target_os = "macos") { 7 } else { 10 };
        for n in [0, 1, 3, other_bus, 12, 13, 14, 34] {
            assert_eq!(signal_name(n), None, "{n}");
        }
    }

    /// A signal is returned as 128 + its number, as a shell gives it, and
    /// a code as it is.
    ///
    /// Mutation: return a signal as 1 or as its number; this test fails.
    #[test]
    fn a_signal_exits_with_128_plus_its_number() {
        assert_eq!(Termination::Signaled(11).exit_code(), 139);
        assert_eq!(Termination::Signaled(6).exit_code(), 134);
        assert_eq!(Termination::Exited(3).exit_code(), 3);
        assert_eq!(
            Termination::Exited(-1_073_741_819).exit_code(),
            -1_073_741_819
        );
    }

    /// A process that exits has its code; on Unix one killed by a signal
    /// has that signal and no code.
    ///
    /// Mutation: take every status as a code, or a signal as code 1; this
    /// test fails on Unix (Windows has only the code to check).
    #[test]
    fn how_a_process_terminated_is_its_code_or_its_signal() {
        let (shell, flag): (OsString, &str) = match std::env::var_os("ComSpec") {
            Some(cmd) => (cmd, "/C"),
            None => ("/bin/sh".into(), "-c"),
        };
        let run = |script: &str| {
            let status = Command::new(&shell).args([flag, script]).status().unwrap();
            Termination::of(status)
        };
        assert_eq!(run("exit 7"), Termination::Exited(7));
        if cfg!(unix) {
            assert_eq!(run("kill -SEGV $$"), Termination::Signaled(11));
        }
    }

    /// The command runs the program with its arguments in the root, with
    /// the variables given and nothing else.
    ///
    /// Mutation: leave out `env_clear`, the variables, the arguments, or
    /// the working directory, or use another; this test fails.
    #[test]
    fn a_program_runs_in_the_root_with_the_environment_given() {
        let env = Env::from_pairs([("ONLY".into(), "1".into())], NameCase::Insensitive);
        let args = [OsString::from("--exact"), OsString::from("t")];
        let cmd = command(Path::new("C:/p/app.exe"), &args, &env, Path::new("C:/p"));
        assert_eq!(cmd.get_program(), OsStr::new("C:/p/app.exe"));
        assert_eq!(cmd.get_args().collect::<Vec<_>>(), ["--exact", "t"]);
        assert_eq!(cmd.get_current_dir(), Some(Path::new("C:/p")));
        let vars: Vec<_> = cmd.get_envs().collect();
        assert_eq!(vars, [(OsStr::new("ONLY"), Some(OsStr::new("1")))]);
        // `env_clear` leaves no trace in `get_envs`; a program that prints
        // its environment shows it took effect.
        let (shell, list): (OsString, &[&str]) = match std::env::var_os("ComSpec") {
            Some(cmd) => (cmd, &["/C", "set"]),
            None => ("/usr/bin/env".into(), &[]),
        };
        let list: Vec<OsString> = list.iter().map(OsString::from).collect();
        let printed = command(Path::new(&shell), &list, &env, &std::env::temp_dir())
            .output()
            .unwrap()
            .stdout;
        let printed = String::from_utf8_lossy(&printed);
        assert!(printed.contains("ONLY=1"), "{printed}");
        assert!(!printed.contains("CARGO_PKG_NAME="), "{printed}");
    }

    /// A path in the current directory is shown relative to it, and one
    /// elsewhere as it is.
    ///
    /// Mutation: show every path as it is, or strip another prefix; this
    /// test fails.
    #[test]
    fn a_program_is_shown_relative_to_the_current_directory() {
        let cwd = Path::new("C:/p");
        assert_eq!(
            shown(Path::new("C:/p/target/debug/app.exe"), cwd),
            Path::new("target/debug/app.exe")
        );
        assert_eq!(
            shown(Path::new("D:/other/app.exe"), cwd),
            Path::new("D:/other/app.exe")
        );
    }
}

//! Starting a program cuno built: what `cuno run` and the test runner both
//! decide the same way (`docs/en/specs/architecture.md`, "What goes in
//! `cuno-core`"). How its standard streams are handled is the caller's:
//! `cuno run` leaves them connected, the test runner captures them.

use std::ffi::OsString;
use std::path::Path;
use std::process::Command;

use crate::Env;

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
/// a crash are. Any other code has none, `3` among them: an MSVC Debug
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
    // signal; a stopped one is never waited for here, so the 0 is not met.
    Termination::Signaled(status.signal().unwrap_or(0))
}

/// Never called: Windows has no signals, and every status there has an
/// exit code. Failure is the answer only so the function is total.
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
/// any other number, or another system, has none and is shown as a number.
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
    /// What it wrote to stdout, up to when it ended or was stopped.
    pub stdout: Vec<u8>,
    /// What it wrote to stderr, likewise.
    pub stderr: Vec<u8>,
    /// Whether the limit passed and it was stopped.
    pub timed_out: bool,
}

/// Runs `command` with no standard input and its output captured, like
/// [`Command::output`], stopping it once `limit` has passed: the program
/// and every program it started, so that none is left running or holding
/// the output open (`docs/en/specs/testing.md`, "Execution", the time
/// limit). On Windows they are put in a job object and the job is ended;
/// on Linux and macOS the program starts a process group of its own and
/// the group is killed. With no limit it waits as long as the program
/// runs.
pub fn output_within(
    command: &mut Command,
    limit: Option<std::time::Duration>,
) -> std::io::Result<Limited> {
    use std::io::Read;
    use std::process::Stdio;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(command, 0);
    let mut child = command.spawn()?;
    let tree = Tree::of(&child);
    // Each pipe drained on its own thread, so a program that fills one
    // cannot stall; the bytes come back over a channel, so that waiting for
    // them is bounded by the same deadline when a program it started keeps
    // a pipe open after it exits.
    let drain = |pipe: Option<Box<dyn Read + Send>>| {
        let (send, receive) = mpsc::channel();
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_end(&mut bytes);
            }
            let _ = send.send(bytes);
        });
        receive
    };
    let stdout = drain(child.stdout.take().map(|p| Box::new(p) as _));
    let stderr = drain(child.stderr.take().map(|p| Box::new(p) as _));
    let deadline = limit.map(|limit| Instant::now() + limit);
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
    // What the program left behind holding a pipe ends with it: at the
    // deadline when there is one.
    let collect = |pipe: mpsc::Receiver<Vec<u8>>| match deadline {
        Some(deadline) => pipe
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .ok(),
        None => pipe.recv().ok(),
    };
    let out = collect(stdout);
    let err = collect(stderr);
    if out.is_none() || err.is_none() {
        tree.end(&mut child);
    }
    Ok(Limited {
        status,
        stdout: out.unwrap_or_default(),
        stderr: err.unwrap_or_default(),
        timed_out,
    })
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
    /// closed. What `child` starts after this is in it too; what it started
    /// in the instructions before is not, which nothing short of starting
    /// it suspended could close.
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

    /// Ends the program and everything in its job.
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
/// it leads.
#[cfg(unix)]
struct Tree {
    group: rustix::process::Pid,
}

#[cfg(unix)]
impl Tree {
    fn of(child: &std::process::Child) -> Tree {
        Tree {
            group: rustix::process::Pid::from_child(child),
        }
    }

    /// Kills the whole group.
    fn end(&self, child: &mut std::process::Child) {
        let _ = rustix::process::kill_process_group(self.group, rustix::process::Signal::KILL);
        let _ = child.kill();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    /// Past its limit a program is stopped, and says so, at once rather
    /// than when it would have ended; one within it runs to its end.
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
    use crate::NameCase;
    use std::ffi::OsStr;

    /// Each code in the spec's table is named as it says; any other, `3`,
    /// Ctrl+C's `0xC000013A`, `-1`, or a code one bit away from a named
    /// one, is not.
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
    /// Mutation: drop, rename or renumber an entry, name another number,
    /// give macOS Linux's numbers, or name signals elsewhere; this test
    /// fails.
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

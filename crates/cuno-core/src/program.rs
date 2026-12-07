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

#[cfg(test)]
mod tests {
    use super::*;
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

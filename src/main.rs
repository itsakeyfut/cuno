//! The `cuno` binary: collects what only the process has, passes it to
//! `cuno_cli::run`, and exits with the code that function returns. Nothing
//! else goes in `src/` (`docs/en/specs/architecture.md`, "What goes in
//! `src/` and `cuno-cli`").

use std::io::IsTerminal;

use anstream::AutoStream;

fn main() {
    #[cfg(unix)]
    end_tests_when_stopped();
    let code = cuno_cli::run(cuno_cli::Process {
        args: std::env::args_os().collect(),
        env: cuno_core::Env::from_process(),
        cwd: std::env::current_dir().map_err(|e| e.to_string()),
        host: cuno_cli::HostOs::current(),
        temp: std::env::temp_dir(),
        exe: std::env::current_exe().map_err(|e| e.to_string()),
        // The default number of jobs; 1 when the system does not report it.
        cores: std::thread::available_parallelism().map_or(std::num::NonZeroU32::MIN, |n| {
            std::num::NonZeroU32::try_from(n).unwrap_or(std::num::NonZeroU32::MAX)
        }),
        stdout_is_terminal: std::io::stdout().is_terminal(),
        stderr_is_terminal: std::io::stderr().is_terminal(),
        stderr_width: stderr_width(),
        // cuno decides whether to color and writes escape codes itself. On a
        // Windows console these turn on its support for them, or are turned
        // into console calls where it has none; through a pipe they pass
        // unchanged.
        stdout: Box::new(AutoStream::always(std::io::stdout())),
        stderr: Box::new(AutoStream::always(std::io::stderr())),
        stdin: Box::new(std::io::stdin().lock()),
        stdin_is_terminal: std::io::stdin().is_terminal(),
    });
    if code != 0 {
        std::process::exit(code);
    }
    // A panic anywhere exits with Rust's own code, 101, the spec's code for an
    // internal error. This holds while `panic = "abort"` is not set in any
    // profile; tests/cli.rs, `a_panic_exits_101`, guards it.
}

/// The width of the console standard error writes to, in columns.
#[cfg(windows)]
#[allow(unsafe_code)]
fn stderr_width() -> Option<usize> {
    use windows_sys::Win32::System::Console::{
        CONSOLE_SCREEN_BUFFER_INFO, GetConsoleScreenBufferInfo, GetStdHandle, STD_ERROR_HANDLE,
    };
    // SAFETY: the handle is the process's own standard error, and the
    // structure is written whole by the call before it is read.
    unsafe {
        let mut info: CONSOLE_SCREEN_BUFFER_INFO = std::mem::zeroed();
        if GetConsoleScreenBufferInfo(GetStdHandle(STD_ERROR_HANDLE), &mut info) == 0 {
            return None;
        }
        let columns = i32::from(info.srWindow.Right) - i32::from(info.srWindow.Left) + 1;
        usize::try_from(columns).ok()
    }
}

/// The width of the terminal standard error writes to, in columns, as the
/// terminal itself reports it: shells do not export `COLUMNS` to the
/// programs they run.
#[cfg(unix)]
fn stderr_width() -> Option<usize> {
    let size = rustix::termios::tcgetwinsize(std::io::stderr()).ok()?;
    Some(usize::from(size.ws_col))
}

/// No way to ask elsewhere: the shell's default is used.
#[cfg(not(any(windows, unix)))]
fn stderr_width() -> Option<usize> {
    None
}

/// On Ctrl+C, `SIGTERM` or `SIGHUP`, ends the tests that are running before
/// cuno exits: each runs in its own process group, which the terminal's
/// Ctrl+C does not reach (`docs/en/specs/testing.md`, "Execution"). A
/// `SIGTERM` or `SIGHUP`, which reaches cuno alone, is passed on to the
/// build steps, which share cuno's group (`docs/en/specs/build.md`,
/// "Parallelism and priority"). Exits with 128 plus the signal number, as
/// a process ended by that signal does.
#[cfg(unix)]
fn end_tests_when_stopped() {
    use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
    let Ok(mut signals) = signal_hook::iterator::Signals::new([SIGINT, SIGTERM, SIGHUP]) else {
        return;
    };
    std::thread::spawn(move || {
        if let Some(signal) = signals.forever().next() {
            match signal {
                SIGTERM => cuno_core::program::forward_stop(cuno_core::program::Stop::Terminate),
                SIGHUP => cuno_core::program::forward_stop(cuno_core::program::Stop::HangUp),
                _ => {}
            }
            cuno_core::program::end_running();
            std::process::exit(128 + signal);
        }
    });
}

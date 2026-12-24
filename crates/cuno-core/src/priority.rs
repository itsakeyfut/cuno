//! The priority a build step runs at (`docs/en/specs/build.md`,
//! "Parallelism and priority"): below normal by default, so a build that
//! uses every core still leaves the application the user is working in to
//! run first.

use std::process::Command;

/// The priority a build step is started at. There is no value above
/// normal: raised, a build would stall the user's own applications, and
/// Linux and macOS allow it only to an administrator.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Priority {
    /// Below normal: Windows' `BELOW_NORMAL_PRIORITY_CLASS`, nice 10
    /// elsewhere.
    #[default]
    Low,
    /// No change: the step starts as any child of cuno does. On Windows
    /// that is normal, unless cuno itself runs below normal or at idle,
    /// which the step then inherits.
    Normal,
}

/// The nice value `Priority::Low` gives a step on Linux and macOS.
#[cfg(unix)]
const LOW_NICE: i32 = 10;

impl Priority {
    /// The value as `[build] priority` and `--priority` spell it, or
    /// `None` for any other text.
    pub fn parse(text: &str) -> Option<Priority> {
        match text {
            "low" => Some(Priority::Low),
            "normal" => Some(Priority::Normal),
            _ => None,
        }
    }

    /// Sets this priority on `command`, for the process it starts. The
    /// processes that one starts in turn (the compilers a recipe's CMake
    /// runs) inherit it, on Windows as on Linux and macOS.
    ///
    /// On Windows it sets the command's creation flags, which replace any
    /// set before; no caller sets other flags.
    pub fn apply(self, command: &mut Command) {
        match self {
            Priority::Normal => {}
            Priority::Low => lower(command),
        }
    }
}

#[cfg(windows)]
fn lower(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetPriorityClass};
    // SAFETY: `GetCurrentProcess` returns a pseudo handle that needs no
    // closing, and `GetPriorityClass` only reads that process's class.
    #[allow(unsafe_code)]
    let own = unsafe { GetPriorityClass(GetCurrentProcess()) };
    if let Some(class) = low_class(own) {
        command.creation_flags(class);
    }
}

/// The class a low step is started at when cuno runs at `own`: below
/// normal, unless cuno is already at idle, which the step then inherits
/// (`docs/en/specs/build.md`, "Parallelism and priority"). An explicit
/// class would raise it above cuno.
#[cfg(windows)]
fn low_class(own: u32) -> Option<u32> {
    use windows_sys::Win32::System::Threading::{BELOW_NORMAL_PRIORITY_CLASS, IDLE_PRIORITY_CLASS};
    (own != IDLE_PRIORITY_CLASS).then_some(BELOW_NORMAL_PRIORITY_CLASS)
}

#[cfg(unix)]
#[allow(unsafe_code)]
fn lower(command: &mut Command) {
    use std::os::unix::process::CommandExt;
    // SAFETY: the closure runs in the child between fork and exec, where
    // only async-signal-safe calls are allowed; it makes two system calls,
    // `getpriority` and `setpriority`, and allocates nothing.
    unsafe {
        command.pre_exec(|| {
            // The priority is a courtesy: where the OS refuses it (a
            // sandbox that filters the call), the step runs at cuno's own
            // priority rather than failing to start.
            if let Some(nice) = rustix::process::getpriority_process(None)
                .ok()
                .and_then(low_nice)
            {
                let _ = rustix::process::setpriority_process(None, nice);
            }
            Ok(())
        });
    }
}

/// The nice value a low step is set to when cuno runs at `own`: 10,
/// unless cuno is already niced further, which the step then keeps.
/// Setting it lower would need an administrator.
#[cfg(unix)]
fn low_nice(own: i32) -> Option<i32> {
    (own < LOW_NICE).then_some(LOW_NICE)
}

/// Raises this process to normal priority, for a test that checks the
/// priority a child starts at. A child inherits a class below normal (CI's
/// Windows runner starts the tests below normal), and a `Normal` child
/// could then not be told from a `Low` one. It panics when the class
/// cannot be raised. Not for cuno itself, which keeps the class it was
/// started at.
#[cfg(windows)]
#[doc(hidden)]
#[allow(unsafe_code)]
pub fn raise_to_normal_for_tests() {
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, GetPriorityClass, NORMAL_PRIORITY_CLASS, SetPriorityClass,
    };
    // SAFETY: the pseudo handle of this process, which needs no closing.
    let class = unsafe {
        SetPriorityClass(GetCurrentProcess(), NORMAL_PRIORITY_CLASS);
        GetPriorityClass(GetCurrentProcess())
    };
    assert_eq!(
        class, NORMAL_PRIORITY_CLASS,
        "the tests could not run at normal priority"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A low step is never started above cuno: on Windows below normal
    /// unless cuno is at idle, on Linux and macOS nice 10 unless cuno is
    /// niced further.
    ///
    /// Mutation: give the class or the nice value whatever cuno runs at;
    /// this test fails.
    #[test]
    fn a_low_step_is_never_raised_above_cuno() {
        #[cfg(windows)]
        {
            use windows_sys::Win32::System::Threading::{
                ABOVE_NORMAL_PRIORITY_CLASS, BELOW_NORMAL_PRIORITY_CLASS, IDLE_PRIORITY_CLASS,
                NORMAL_PRIORITY_CLASS,
            };
            assert_eq!(low_class(IDLE_PRIORITY_CLASS), None);
            for own in [
                NORMAL_PRIORITY_CLASS,
                ABOVE_NORMAL_PRIORITY_CLASS,
                BELOW_NORMAL_PRIORITY_CLASS,
            ] {
                assert_eq!(
                    low_class(own),
                    Some(BELOW_NORMAL_PRIORITY_CLASS),
                    "{own:#x}"
                );
            }
        }
        #[cfg(unix)]
        {
            assert_eq!(low_nice(0), Some(10));
            assert_eq!(low_nice(-5), Some(10));
            assert_eq!(low_nice(10), None);
            assert_eq!(low_nice(15), None);
        }
    }

    /// The two values are read as written, and nothing else is a value.
    ///
    /// Mutation: read `high` as a value, or swap the two; this test fails.
    #[test]
    fn the_two_values_are_read_as_written() {
        assert_eq!(Priority::parse("low"), Some(Priority::Low));
        assert_eq!(Priority::parse("normal"), Some(Priority::Normal));
        assert_eq!(Priority::parse("high"), None);
        assert_eq!(Priority::parse("Low"), None);
        assert_eq!(Priority::default(), Priority::Low);
    }

    /// The priority class a child started with `priority` runs at.
    #[cfg(windows)]
    #[allow(unsafe_code)]
    fn child_class(priority: Priority) -> u32 {
        use std::os::windows::io::AsRawHandle;
        let mut command = Command::new("ping");
        command
            .args(["-n", "3", "127.0.0.1"])
            .stdout(std::process::Stdio::null());
        priority.apply(&mut command);
        let mut child = command.spawn().unwrap();
        // SAFETY: the child's own handle, open until `wait` below.
        let class = unsafe {
            windows_sys::Win32::System::Threading::GetPriorityClass(child.as_raw_handle())
        };
        let _ = child.kill();
        let _ = child.wait();
        class
    }

    /// `Low` starts the child below normal and `Normal` leaves it at
    /// normal.
    ///
    /// Mutation: apply nothing for `Low`, or lower `Normal` too; this test
    /// fails.
    #[cfg(windows)]
    #[test]
    fn a_child_runs_at_the_priority_given() {
        use windows_sys::Win32::System::Threading::{
            BELOW_NORMAL_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS,
        };
        raise_to_normal_for_tests();
        assert_eq!(child_class(Priority::Low), BELOW_NORMAL_PRIORITY_CLASS);
        assert_eq!(child_class(Priority::Normal), NORMAL_PRIORITY_CLASS);
    }

    /// `Low` starts the child at nice 10, or at cuno's own where that is
    /// already further, and `Normal` leaves it as cuno's.
    ///
    /// Mutation: apply nothing for `Low`, or lower `Normal` too; this test
    /// fails.
    #[cfg(unix)]
    #[test]
    fn a_child_runs_at_the_priority_given() {
        let nice = |priority: Priority| -> i32 {
            let mut command = Command::new("sh");
            command.args(["-c", "ps -o nice= -p $$"]);
            priority.apply(&mut command);
            let out = command.output().unwrap();
            String::from_utf8(out.stdout)
                .unwrap()
                .trim()
                .parse()
                .unwrap()
        };
        let own = nice(Priority::Normal);
        assert_eq!(nice(Priority::Low), own.max(LOW_NICE));
    }
}
